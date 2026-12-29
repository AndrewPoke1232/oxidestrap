//! Tier 1 Feature Coverage E2E Tests for OxideStrap 24 QoL Improvements.
//!
//! Covers happy-path functional contracts across all 24 features (F1–F24), 5 tests per feature
//! (120 tests total), exercising opaque-box CLI, on-disk JSON/Zip/Mod/Log contracts, public APIs,
//! and headless UI surfaces in isolated per-test sandboxes.
//!
//! Run:
//! `cargo test --test qol_e2e_t1`

mod qol_common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eframe::egui;
use serde_json::{json, Value};

use oxidestrap::backup::{BackupManager, BackupPaths};
use oxidestrap::config::{
    AppConfig, AppState, Paths, RenderingApi, ServerHistoryEntry, ServerHistorySort, ServerStatus,
    SoundTheme, UNLIMITED_FPS,
};
use oxidestrap::fastflags::catalog::{
    FastFlagCatalogCache, FastFlagFilterState, FlagCategory, FlagCatalog, FlagScope,
    OnlineFlagCatalog, OnlineFlagItem,
};
use oxidestrap::fastflags::manager::{FastFlagManager, FastFlagUndoHistory, FlagSection, PresetUpdate};
use oxidestrap::fastflags::presets::{
    apply_preset_to_json, is_preset_applied_to_json, ENGINEERING_PRESETS, PRESET_GRAY_SKYBOX,
    PRESET_MICROPROFILER, PRESET_WIREFRAME,
};
use oxidestrap::installer::registry::{
    RegistryManager, TRAY_STARTUP_VALUE_NAME, WINDOWS_RUN_SUBKEY,
};
use oxidestrap::launcher::cleaner::{CleanOptions, RobloxCleaner};
use oxidestrap::launcher::crash_doctor::{CrashDoctor, DiagnosticSeverity};
use oxidestrap::launcher::log_watcher::{
    find_latest_roblox_log_with_filter, parse_log_line, process_log_stream_line, LogEntry,
    LogLevel, LogMirror, LogSearchOptions, LogSourceType, LogTargetFilter,
};
use oxidestrap::launcher::os_compat::OsInfo;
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
    compute_overlay_workarea_origin, is_high_ping_alert, render_banner_to_rgba_image_with_options,
    OverlayBannerKind, OverlayLifecycle, OverlayOptions, ParsedOverlayBanner,
};
use oxidestrap::ui::style::StyleManager;
use oxidestrap::ui::tabs::command_palette::filter_palette_indices;
use oxidestrap::ui::tabs::server_history_panel::{
    escape_csv_field, export_server_history_csv, export_server_history_json,
    export_server_history_to_file, format_place_job_pair, format_roblox_web_url,
    sort_and_filter_server_history,
};

use qol_common::{
    active_server_state_json, assert_json_fields, create_mod_pack, create_test_png,
    create_zip_fixture, create_zip_slip_fixture, default_config_json, default_state_json,
    format_roblox_log_line, merge_json_fields, read_json_file, read_studio_flags_stripped,
    run_oxidestrap_cli, server_history_entry_json, valid_test_ogg_bytes, write_json_file,
    write_profile_json, write_roblox_log_file, write_studio_flags_json, QolTestSandbox,
};

// ============================================================================
// Private Local Helpers
// ============================================================================

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(1_700_000_000)
}

/// Safely configures `cfg_val` to open the FastFlags tab on startup without triggering
/// `config.json` serde quarantine if `startup_tab` is an enum without a `"FastFlags"` variant.
/// Returns `false` if neither `startup_tab` nor `last_active_tab` exists in `cfg_val`.
fn configure_fastflags_startup_tab_json(cfg_val: &mut Value) -> bool {
    let has_startup = cfg_val.get("startup_tab").is_some();
    let has_last = cfg_val.get("last_active_tab").is_some();
    if !has_startup && !has_last {
        return false;
    }

    if has_startup {
        let mut probe = cfg_val.clone();
        merge_json_fields(&mut probe, &[("startup_tab", json!("FastFlags"))]);
        if has_last {
            merge_json_fields(&mut probe, &[("last_active_tab", json!("FastFlags"))]);
        }
        if serde_json::from_value::<AppConfig>(probe).is_ok() {
            merge_json_fields(cfg_val, &[("startup_tab", json!("FastFlags"))]);
            if has_last {
                merge_json_fields(cfg_val, &[("last_active_tab", json!("FastFlags"))]);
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
                    ("last_active_tab", json!("FastFlags")),
                ],
            );
            if serde_json::from_value::<AppConfig>(probe_remember).is_ok() {
                merge_json_fields(
                    cfg_val,
                    &[
                        ("startup_tab", json!("RememberLast")),
                        ("last_active_tab", json!("FastFlags")),
                    ],
                );
                return true;
            }
        }
        merge_json_fields(cfg_val, &[("last_active_tab", json!("FastFlags"))]);
        return true;
    }

    true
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

fn find_text_center_in_shape(shape: &egui::epaint::Shape, needle: &str) -> Option<egui::Pos2> {
    match shape {
        egui::epaint::Shape::Vec(children) => {
            for child in children {
                if let Some(pos) = find_text_center_in_shape(child, needle) {
                    return Some(pos);
                }
            }
            None
        }
        egui::epaint::Shape::Text(ts) => {
            if ts.galley.text() == needle {
                Some(ts.visual_bounding_rect().center())
            } else {
                None
            }
        }
        _ => None,
    }
}

fn find_text_center(output: &egui::FullOutput, needle: &str) -> Option<egui::Pos2> {
    for clipped in &output.shapes {
        if let Some(pos) = find_text_center_in_shape(&clipped.shape, needle) {
            return Some(pos);
        }
    }
    None
}

fn click_pos_tall(ctx: &egui::Context, win: &mut MainWindow, pos: egui::Pos2) -> egui::FullOutput {
    let size = egui::vec2(1280.0, 2600.0);
    let _ = run_window_frame_with_size(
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
    run_window_frame_with_size(ctx, win, Vec::new(), egui::Modifiers::NONE, size)
}

fn create_headless_ctx() -> egui::Context {
    let ctx = egui::Context::default();
    StyleManager::setup_fonts(&ctx);
    ctx
}

fn run_window_frame(
    ctx: &egui::Context,
    win: &mut MainWindow,
    events: Vec<egui::Event>,
    modifiers: egui::Modifiers,
) -> egui::FullOutput {
    run_window_frame_with_size(ctx, win, events, modifiers, egui::vec2(1024.0, 768.0))
}

fn run_window_frame_with_size(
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

fn send_key_frame(
    ctx: &egui::Context,
    win: &mut MainWindow,
    key: egui::Key,
    modifiers: egui::Modifiers,
) -> egui::FullOutput {
    let _ = run_window_frame(
        ctx,
        win,
        vec![egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        }],
        modifiers,
    );
    // Second frame renders the post-shortcut UI state cleanly
    run_window_frame(ctx, win, Vec::new(), egui::Modifiers::NONE)
}

fn send_key_frame_tall(
    ctx: &egui::Context,
    win: &mut MainWindow,
    key: egui::Key,
    modifiers: egui::Modifiers,
) -> egui::FullOutput {
    let size = egui::vec2(1280.0, 2600.0);
    let _ = run_window_frame_with_size(
        ctx,
        win,
        vec![egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        }],
        modifiers,
        size,
    );
    run_window_frame_with_size(ctx, win, Vec::new(), egui::Modifiers::NONE, size)
}

fn ctrl_modifiers() -> egui::Modifiers {
    egui::Modifiers {
        ctrl: true,
        command: true,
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

static T1_REG_SEQ: AtomicU64 = AtomicU64::new(1);

struct IsolatedT1RegGuard {
    subkey: String,
}

impl IsolatedT1RegGuard {
    fn new(tag: &str) -> Self {
        let seq = T1_REG_SEQ.fetch_add(1, Ordering::SeqCst);
        Self {
            subkey: format!(
                r"Software\OxideStrapTest\{}_{}_{}",
                tag,
                std::process::id(),
                seq
            ),
        }
    }
}

impl Drop for IsolatedT1RegGuard {
    fn drop(&mut self) {
        let _ = RegistryManager::remove_tray_startup_in_subkey(&self.subkey);
        #[cfg(windows)]
        unsafe {
            use std::ffi::OsStr;
            use std::os::windows::ffi::OsStrExt;
            use windows_sys::Win32::System::Registry::{RegDeleteKeyW, HKEY_CURRENT_USER};

            let to_w = |s: &str| -> Vec<u16> {
                OsStr::new(s)
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect()
            };
            let sub_w = to_w(&self.subkey);
            let _ = RegDeleteKeyW(HKEY_CURRENT_USER, sub_w.as_ptr());
            let parent_w = to_w(r"Software\OxideStrapTest");
            let _ = RegDeleteKeyW(HKEY_CURRENT_USER, parent_w.as_ptr());
        }
    }
}

fn make_history_entry(
    place_id: Option<u64>,
    job_id: Option<&str>,
    game_name: Option<&str>,
    username: Option<&str>,
    ip: &str,
    location: &str,
    ping_ms: Option<u32>,
    timestamp: u64,
) -> ServerHistoryEntry {
    serde_json::from_value::<ServerHistoryEntry>(json!({
        "place_id": place_id,
        "job_id": job_id,
        "game_name": game_name,
        "username": username,
        "server_ip": ip,
        "location": location,
        "ping_ms": ping_ms,
        "timestamp": timestamp,
    }))
    .expect("deserialize ServerHistoryEntry")
}

fn make_log_entry(level: LogLevel, channel: &str, msg: &str, in_game: bool) -> LogEntry {
    LogEntry {
        timestamp: "2026-12-02T02:00:00.000Z".to_string(),
        uptime_sec: Some(10.0),
        thread_id: Some(0x1a2b),
        level,
        channel: channel.to_string(),
        message: msg.to_string(),
        raw: format!("2026-12-02T02:00:00.000Z,10.000,1a2b,6,{} {} {}", level.as_str(), channel, msg),
        in_game,
    }
}

// ============================================================================
// F1: Per-Game Auto-Profiles (PlaceId rules) — 5 tests
// ============================================================================

#[test]
fn t1_f01_01_config_place_profile_rules_json_roundtrip() {
    let sandbox = QolTestSandbox::with_prefix("t1_f01_01");
    let _env = sandbox.enter_in_process_env();

    let defaults = default_config_json();
    assert!(
        defaults.get("place_profile_rules").is_some(),
        "AppConfig default JSON must define 'place_profile_rules'"
    );

    let mut cfg_val = defaults;
    merge_json_fields(
        &mut cfg_val,
        &[(
            "place_profile_rules",
            json!({
                "1818": "Competitive",
                "4483381587": "MaxGraphics"
            }),
        )],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let loaded = AppConfig::load();
    let reserialized = serde_json::to_value(&loaded).expect("serialize AppConfig");
    assert_json_fields(
        &reserialized,
        &[(
            "place_profile_rules",
            json!({
                "1818": "Competitive",
                "4483381587": "MaxGraphics"
            }),
        )],
    );
}

#[test]
fn t1_f01_02_state_auto_profile_restore_snapshot_roundtrip() {
    let sandbox = QolTestSandbox::with_prefix("t1_f01_02");
    let _env = sandbox.enter_in_process_env();

    let defaults = default_state_json();
    assert!(
        defaults.get("auto_profile_restore").is_some(),
        "AppState default JSON must define 'auto_profile_restore'"
    );

    let mut orig_cfg = default_config_json();
    merge_json_fields(&mut orig_cfg, &[("target_fps", json!(144))]);

    let mut state_val = defaults;
    merge_json_fields(
        &mut state_val,
        &[(
            "auto_profile_restore",
            json!({
                "original_config": orig_cfg,
                "active_pids": [4242],
                "last_applied_profile": "Competitive"
            }),
        )],
    );
    write_json_file(&Paths::state_file(), &state_val).expect("write state.json");

    let loaded = AppState::load_raw();
    loaded.save().expect("save AppState");
    let disk = read_json_file(&Paths::state_file()).expect("read state.json");
    let restore = disk
        .get("auto_profile_restore")
        .expect("auto_profile_restore key must persist in state.json");
    assert_eq!(restore["original_config"]["target_fps"], json!(144));
    assert_eq!(restore["active_pids"], json!([4242]));
    assert_eq!(restore["last_applied_profile"], json!("Competitive"));
}

#[test]
fn t1_f01_03_saved_profile_loads_while_preserving_place_rules() {
    let sandbox = QolTestSandbox::with_prefix("t1_f01_03");
    let _harness = sandbox.enter_in_process_harness();

    let mut comp_cfg = AppConfig::default();
    comp_cfg.target_fps = 9999;
    ProfileManager::save_profile_in(&sandbox.profiles_dir(), "Competitive", &comp_cfg)
        .expect("save Competitive profile");

    let mut cur_val = default_config_json();
    merge_json_fields(
        &mut cur_val,
        &[("place_profile_rules", json!({"1818": "Competitive"}))],
    );
    write_json_file(&Paths::config_file(), &cur_val).expect("write config.json");
    let current = AppConfig::load();

    let loaded_prof =
        ProfileManager::load_profile_from(&sandbox.profiles_dir(), "Competitive", &current)
            .expect("load Competitive profile");
    assert_eq!(loaded_prof.target_fps, 9999);
    assert_eq!(loaded_prof.active_profile_name.as_deref(), Some("Competitive"));

    let loaded_json = serde_json::to_value(&loaded_prof).expect("serialize loaded profile");
    assert_eq!(
        loaded_json
            .get("place_profile_rules")
            .and_then(|m| m.get("1818")),
        Some(&json!("Competitive")),
        "Loading a saved profile must preserve existing place_profile_rules"
    );
}

#[test]
fn t1_f01_04_place_id_deeplink_resolves_bound_profile_flags() {
    let sandbox = QolTestSandbox::with_prefix("t1_f01_04");
    let _env = sandbox.enter_in_process_env();

    let mut comp_cfg = AppConfig::default();
    comp_cfg.target_fps = 9999;
    ProfileManager::save_profile_in(&sandbox.profiles_dir(), "Competitive", &comp_cfg)
        .expect("save Competitive profile");

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[("place_profile_rules", json!({"286090429": "Competitive"}))],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");
    let current = AppConfig::load();
    let current_val = serde_json::to_value(&current).expect("serialize config");

    let params = LaunchParams::parse("roblox://experiences/start?placeId=286090429&gameInstanceId=abc-123");
    assert_eq!(params.place_id, Some(286090429));

    let bound_name = current_val
        .get("place_profile_rules")
        .and_then(|m| m.get(&params.place_id.unwrap().to_string()))
        .and_then(Value::as_str)
        .expect("PlaceId 286090429 must resolve to bound profile name");
    assert_eq!(bound_name, "Competitive");

    let prof = ProfileManager::load_profile_from(&sandbox.profiles_dir(), bound_name, &current)
        .expect("load bound profile");
    let ver_dir = sandbox.create_fake_player_version("version-f01-004");
    FastFlagManager::apply_to_version(&ver_dir, &prof).expect("apply bound profile flags");

    let applied = read_json_file(&ver_dir.join("ClientSettings").join("ClientAppSettings.json"))
        .expect("read ClientAppSettings.json");
    assert_eq!(applied.get("DFIntTaskSchedulerTargetFps"), Some(&json!(9999)));
}

#[test]
fn t1_f01_05_auto_profile_ui_and_prelaunch_hook_wired() {
    let sandbox = QolTestSandbox::with_prefix("t1_f01_05");
    let _harness = sandbox.enter_in_process_harness();

    let mut default_cfg = AppConfig::default();
    default_cfg.target_fps = 60;
    default_cfg.save().expect("save default cfg");

    let mut comp_cfg = AppConfig::default();
    comp_cfg.target_fps = 360;
    ProfileManager::save_profile_in(&sandbox.profiles_dir(), "Comp", &comp_cfg)
        .expect("save Comp profile");

    let mut cfg = AppConfig::load();
    let bound = ProfileManager::bind_place_profiles_batch_in(
        &sandbox.profiles_dir(),
        &mut cfg,
        "https://www.roblox.com/games/1818/Classic",
        "Comp",
    )
    .expect("bind PlaceId 1818 to Comp");
    assert_eq!(bound, vec![1818]);
    cfg.save().expect("save bound cfg");

    // Safe Mode and Studio launches must bypass PlaceId auto-profile overrides
    assert!(!ProfileManager::apply_place_profile_for_launch(
        &mut cfg,
        Some(1818),
        false,
        true
    ));
    assert!(!ProfileManager::apply_place_profile_for_launch(
        &mut cfg,
        Some(1818),
        true,
        false
    ));

    // Normal Player launch applies bound profile and records restore snapshot
    assert!(AppState::load_raw().auto_profile_restore.is_none());
    assert!(ProfileManager::apply_place_profile_for_launch(
        &mut cfg,
        Some(1818),
        false,
        false
    ));
    assert_eq!(cfg.target_fps, 360);
    assert!(AppState::load_raw().auto_profile_restore.is_some());

    // Releasing tracked PID restores previous default configuration
    ProfileManager::register_auto_profile_pid(424_242);
    let restored = ProfileManager::release_auto_profile_pid(Some(424_242))
        .expect("release_auto_profile_pid must restore default config");
    assert_eq!(restored.target_fps, 60);

    // Re-save bound rule and verify Dashboard renders PlaceId Auto-Profile UI
    let mut ui_cfg = AppConfig::load();
    ui_cfg.place_profile_rules.insert(1818, "Comp".to_string());
    ui_cfg.save().expect("save ui_cfg");

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let tab6 = send_key_frame_tall(&ctx, &mut win, egui::Key::Num6, ctrl_modifiers());
    let profiles_pos = find_text_center(&tab6, "Profiles & Backups").expect("Profiles & Backups sub-tab");
    let out = click_pos_tall(&ctx, &mut win, profiles_pos);
    let rendered = extract_egui_texts(&out);
    assert!(
        rendered.contains("Per-Game Auto-Profiles (PlaceId Rules):"),
        "Social & Profiles -> Profiles & Backups must render PlaceId rules section:\n{}",
        rendered
    );
    assert!(
        rendered.contains("Bind Place ID(s)"),
        "Dashboard must render Bind Place ID(s) action:\n{}",
        rendered
    );
    assert!(
        rendered.contains("1818"),
        "Dashboard must render bound PlaceId 1818:\n{}",
        rendered
    );
}

// ============================================================================
// F2: 1-Click Safe Mode Launch (`--safe-mode`) — 5 tests
// ============================================================================

#[test]
fn t1_f02_01_cli_help_documents_safe_mode_flag() {
    let sandbox = QolTestSandbox::with_prefix("t1_f02_01");
    let out = run_oxidestrap_cli(&sandbox, &["--help"]).expect("run --help");

    assert!(out.success, "oxidestrap --help failed: {}", out.stderr);
    assert_eq!(out.exit_code, Some(0));
    assert!(
        out.stdout.contains("--safe-mode"),
        "--help output must document --safe-mode flag:\n{}",
        out.stdout
    );
}

#[test]
fn t1_f02_02_safe_mode_cli_intent_and_launch_pipeline_wired() {
    let sandbox = QolTestSandbox::with_prefix("t1_f02_02");
    let _harness = sandbox.enter_in_process_harness();

    let help = run_oxidestrap_cli(&sandbox, &["--help"]).expect("run --help");
    assert!(help.success, "oxidestrap --help failed: {}", help.stderr);
    assert!(
        help.stdout.contains("--safe-mode"),
        "--help must advertise --safe-mode:\n{}",
        help.stdout
    );

    let mut params = LaunchParams::parse(
        "roblox-player:1+launchmode:play+placelauncherurl:https%3A%2F%2Fassetgame.roblox.com%2Fgame%2FPlaceLauncher.ashx%3Frequest%3DRequestGame%26placeId%3D1818",
    );
    assert!(!params.safe_mode);
    params.safe_mode = true;
    assert!(params.safe_mode);
    assert_eq!(params.place_id, Some(1818));

    let mut cfg = AppConfig::default();
    cfg.target_fps = 240;
    cfg.custom_flags
        .insert("FFlagUserSafeTest".to_string(), json!("True"));
    cfg.save().expect("save config");

    let ver_dir = sandbox.create_fake_player_version("version-f02-02");
    create_mod_pack(
        &sandbox.mod_packs_dir(),
        "SafeModePack",
        &[("textures/safe_test.png", b"PNG_SAFE_TEST")],
    );

    FastFlagManager::apply_to_version(&ver_dir, &cfg).expect("apply flags to version");
    AssetModManager::apply_mods(&ver_dir, &cfg).expect("apply mods to version");
    let version_flags = ver_dir.join("ClientSettings").join("ClientAppSettings.json");
    let deployed_mod = ver_dir.join("content").join("textures").join("safe_test.png");
    assert!(version_flags.is_file());
    assert!(deployed_mod.is_file());

    FastFlagManager::clear_version_flags_for_safe_mode(&ver_dir, false, &cfg)
        .expect("clear version flags for safe mode");
    AssetModManager::strip_mods_for_safe_mode(&ver_dir)
        .expect("strip mods for safe mode");

    assert!(
        !version_flags.exists(),
        "Safe Mode must remove ClientAppSettings.json from target version dir"
    );
    assert!(
        !deployed_mod.exists(),
        "Safe Mode must strip deployed mod files from target version dir"
    );

    let reloaded = AppConfig::load();
    assert_eq!(reloaded.target_fps, 240);
    assert_eq!(
        reloaded.custom_flags.get("FFlagUserSafeTest"),
        Some(&json!("True"))
    );
    assert!(
        sandbox
            .mod_packs_dir()
            .join("SafeModePack")
            .join("content")
            .join("textures")
            .join("safe_test.png")
            .is_file(),
        "Safe Mode must never delete saved mod packs"
    );
}

#[test]
fn t1_f02_03_safe_mode_preserves_user_config_and_profiles_on_disk() {
    let sandbox = QolTestSandbox::with_prefix("t1_f02_03");
    let _harness = sandbox.enter_in_process_harness();

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("target_fps", json!(165)),
            ("custom_flags", json!({"FFlagUserCustom": "True"})),
            ("sound_theme", json!("Minecraft")),
        ],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");
    let pvp_path =
        write_profile_json(&sandbox.profiles_dir(), "PvP", &cfg_val).expect("write PvP profile");

    let ver_dir = sandbox.create_fake_player_version("version-f02-003");
    let cfg = AppConfig::load();
    FastFlagManager::apply_to_version(&ver_dir, &cfg).expect("apply flags");
    AssetModManager::apply_mods(&ver_dir, &cfg).expect("apply mods");
    assert!(ver_dir.join("ClientSettings").join("ClientAppSettings.json").is_file());

    FastFlagManager::clear_version_flags_for_safe_mode(&ver_dir, false, &cfg)
        .expect("clear version flags for safe mode");
    AssetModManager::strip_mods_for_safe_mode(&ver_dir).expect("strip mods for safe mode");
    assert!(!ver_dir.join("ClientSettings").join("ClientAppSettings.json").exists());
    assert!(!ver_dir.join(".oxidestrap_mod_manifest.json").exists());

    let reloaded = AppConfig::load();
    assert_eq!(reloaded.target_fps, 165);
    assert_eq!(
        reloaded.custom_flags.get("FFlagUserCustom"),
        Some(&json!("True"))
    );
    assert_eq!(reloaded.sound_theme, SoundTheme::Minecraft);
    assert!(pvp_path.is_file(), "Saved profile PvP.json must remain intact");
}

#[test]
fn t1_f02_04_safe_mode_ui_action_and_command_palette_wired() {
    let sandbox = QolTestSandbox::with_prefix("t1_f02_04");
    let _harness = sandbox.enter_in_process_harness();

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();

    let dash_out = send_key_frame_tall(&ctx, &mut win, egui::Key::Num1, ctrl_modifiers());
    let dash_txt = extract_egui_texts(&dash_out);
    assert!(
        dash_txt.contains("Launch in Safe Mode"),
        "Dashboard must render 1-click Launch in Safe Mode button:\n{}",
        dash_txt
    );

    let _ = send_key_frame(&ctx, &mut win, egui::Key::K, ctrl_modifiers());
    let _ = run_window_frame(
        &ctx,
        &mut win,
        vec![egui::Event::Text("safe mode".to_string())],
        egui::Modifiers::NONE,
    );
    let palette_out = run_window_frame(&ctx, &mut win, Vec::new(), egui::Modifiers::NONE);
    let palette_txt = extract_egui_texts(&palette_out);
    assert!(
        palette_txt.contains("Action: Launch Roblox in Safe Mode"),
        "Command Palette must surface Safe Mode action when searching 'safe mode':\n{}",
        palette_txt
    );
    assert!(!filter_palette_indices("safe mode").is_empty());
}

#[test]
fn t1_f02_05_safe_mode_leaves_mods_dir_untouched_after_version_setup() {
    let sandbox = QolTestSandbox::with_prefix("t1_f02_05");
    let _harness = sandbox.enter_in_process_harness();

    let ver_dir = sandbox.create_fake_player_version("version-f02-005");
    let ogg = valid_test_ogg_bytes();
    let pack_dir = create_mod_pack(
        &sandbox.mod_packs_dir(),
        "TestPack",
        &[("sounds/ouch.ogg", &ogg), ("textures/sky.png", b"PNG_SKY_TEST")],
    );

    let mut cfg = AppConfig::default();
    cfg.target_fps = 144;
    cfg.save().expect("save config");

    FastFlagManager::apply_to_version(&ver_dir, &cfg).expect("apply flags");
    AssetModManager::apply_mods(&ver_dir, &cfg).expect("apply mods");

    assert!(ver_dir.join("ClientSettings").join("ClientAppSettings.json").is_file());
    assert!(ver_dir.join("content").join("textures").join("sky.png").is_file());
    assert!(pack_dir.join("content").join("textures").join("sky.png").is_file());

    FastFlagManager::clear_version_flags_for_safe_mode(&ver_dir, false, &cfg)
        .expect("clear version flags for safe mode");
    AssetModManager::strip_mods_for_safe_mode(&ver_dir).expect("strip mods for safe mode");

    assert!(!ver_dir.join("ClientSettings").join("ClientAppSettings.json").exists());
    assert!(!ver_dir.join("content").join("textures").join("sky.png").exists());
    assert!(!ver_dir.join(".oxidestrap_mod_manifest.json").exists());

    assert!(pack_dir.join("content").join("textures").join("sky.png").is_file());
    assert!(pack_dir.join("content").join("sounds").join("ouch.ogg").is_file());
    assert!(Paths::config_file().is_file());
    assert_eq!(AppConfig::load().target_fps, 144);
}

// ============================================================================
// F3: Pre-Launch Crash Doctor Guard — 5 tests
// ============================================================================

#[test]
fn t1_f03_01_crash_doctor_detects_vulkan_d3d11_conflict_critical() {
    let _sandbox = QolTestSandbox::with_prefix("t1_f03_01");
    let cfg = AppConfig::default();
    let flags_json = r#"{"FFlagDebugGraphicsPreferVulkan": "True", "FFlagDebugGraphicsPreferD3D11": "True"}"#;

    let report = CrashDoctor::diagnose_with_cached_log_crash(&cfg, Some(flags_json), None);
    assert!(!report.is_healthy, "Conflicting Vulkan + D3D11 flags must fail health check");

    let crit = report
        .issues
        .iter()
        .find(|i| i.severity == DiagnosticSeverity::CriticalCrashRisk)
        .expect("Must emit CriticalCrashRisk issue");
    assert!(crit.affected_keys.iter().any(|k| k == "FFlagDebugGraphicsPreferVulkan"));
    assert!(crit.affected_keys.iter().any(|k| k == "FFlagDebugGraphicsPreferD3D11"));
}

#[test]
fn t1_f03_02_crash_doctor_detects_deprecated_crash_prone_flags() {
    let _sandbox = QolTestSandbox::with_prefix("t1_f03_02");
    let cfg = AppConfig::default();
    let flags_json = r#"{
        "FFlagDebugGraphicsPreferOpenGL": "True",
        "FFlagDebugDisableGpuCrashHandling": "True",
        "FFlagDebugForceVulkanSurface": "True"
    }"#;

    let report = CrashDoctor::diagnose_with_cached_log_crash(&cfg, Some(flags_json), None);
    let critical_keys: Vec<&str> = report
        .issues
        .iter()
        .filter(|i| i.severity == DiagnosticSeverity::CriticalCrashRisk)
        .flat_map(|i| i.affected_keys.iter().map(String::as_str))
        .collect();

    assert!(critical_keys.contains(&"FFlagDebugGraphicsPreferOpenGL"));
    assert!(critical_keys.contains(&"FFlagDebugDisableGpuCrashHandling"));
    assert!(critical_keys.contains(&"FFlagDebugForceVulkanSurface"));
}

#[test]
fn t1_f03_03_crash_doctor_auto_repair_cleans_conflicts_and_preserves_fps() {
    let _sandbox = QolTestSandbox::with_prefix("t1_f03_03");
    let mut cfg = AppConfig::default();
    cfg.target_fps = 165;
    cfg.rendering_api = RenderingApi::Direct3D11;

    let mut live = r#"{
        "FFlagDebugGraphicsPreferVulkan": "True",
        "FFlagDebugGraphicsDisableVulkan": true,
        "FFlagDebugGraphicsPreferD3D11": "True",
        "FFlagDebugGraphicsPreferOpenGL": "True",
        "DFIntTaskSchedulerTargetFps": 165
    }"#
    .to_string();

    let repair = CrashDoctor::auto_repair(&mut cfg, &mut live);
    assert!(repair.repaired_issues >= 2, "Expected >= 2 repaired issues, got {}", repair.repaired_issues);

    let parsed: Value = serde_json::from_str(&live).expect("Repaired JSON must parse cleanly");
    assert!(parsed.get("FFlagDebugGraphicsPreferOpenGL").is_none());
    assert!(parsed.get("FFlagDebugGraphicsPreferVulkan").is_none());
    assert_eq!(parsed.get("DFIntTaskSchedulerTargetFps"), Some(&json!(165)));

    let post = CrashDoctor::diagnose_with_cached_log_crash(&cfg, Some(&live), None);
    let remaining_crit = post
        .issues
        .iter()
        .filter(|i| i.severity == DiagnosticSeverity::CriticalCrashRisk)
        .count();
    assert_eq!(remaining_crit, 0, "Auto-Repair must eliminate all critical flag conflicts");
}

#[test]
fn t1_f03_04_crash_doctor_prelaunch_guard_wired_in_splash_and_main_window() {
    let sandbox = QolTestSandbox::with_prefix("t1_f03_04");
    let _harness = sandbox.enter_in_process_harness();

    let mut cfg = AppConfig::default();
    cfg.custom_flags
        .insert("FFlagDebugGraphicsPreferVulkan".to_string(), json!("True"));
    cfg.custom_flags
        .insert("FFlagDebugGraphicsPreferD3D11".to_string(), json!("True"));
    cfg.save().expect("save conflicting flags config");

    write_json_file(
        &Paths::roblox_client_settings_file(),
        &json!({
            "FFlagDebugGraphicsPreferVulkan": "True",
            "FFlagDebugGraphicsPreferD3D11": "True"
        }),
    )
    .expect("write live ClientAppSettings.json with conflicting renderers");

    let critical = CrashDoctor::diagnose_prelaunch_critical_flags(&cfg, None);
    assert!(
        !critical.is_empty(),
        "Conflicting Vulkan + D3D11 flags must trigger pre-launch Crash Doctor critical issues"
    );

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let _ = send_key_frame(&ctx, &mut win, egui::Key::Num1, ctrl_modifiers());

    let ctrl_shift = egui::Modifiers {
        ctrl: true,
        command: true,
        shift: true,
        ..Default::default()
    };
    let out = send_key_frame(&ctx, &mut win, egui::Key::L, ctrl_shift);
    let rendered = extract_egui_texts(&out);

    if OsInfo::detect().is_roblox_supported() {
        assert!(
            rendered.contains("Pre-Launch Crash Doctor Guard")
                && rendered.contains("1-Click Auto-Repair & Launch")
                && rendered.contains("Launch Anyway"),
            "Ctrl+Shift+L with conflicting flags must open Pre-Launch Crash Doctor Guard modal:\n{}",
            rendered
        );
    }
    assert!(find_roblox_pids().is_empty());
}

#[test]
fn t1_f03_05_crash_doctor_recovers_trailing_commas_and_detects_log_crash() {
    let sandbox = QolTestSandbox::with_prefix("t1_f03_05");
    let log_lines = vec![format_roblox_log_line(
        "2026-12-02T02:00:00.123Z",
        5.0,
        "10b",
        "Error",
        "FLog::Graphics",
        "Vulkan swapchain failed: VK_ERROR_OUT_OF_DATE_KHR",
    )];
    write_roblox_log_file(
        &sandbox.roblox_logs_dir(),
        "0.650.0_20261202T020000Z_Player_999_last.log",
        &log_lines,
    )
    .expect("write crash log");

    let detected = CrashDoctor::inspect_recent_logs_for_crashes(Some(&sandbox.roblox_logs_dir()))
        .expect("Must detect VK_ERROR_OUT_OF_DATE_KHR crash signature in log");
    assert!(
        detected.contains("VK_ERROR_OUT_OF_DATE_KHR"),
        "Unexpected crash signature: {}",
        detected
    );

    let mut cfg = AppConfig::default();
    cfg.target_fps = 144;
    let mut dirty_json = r#"{
        "DFIntTaskSchedulerTargetFps": 144,
        "FFlagDebugGraphicsPreferOpenGL": "True",
    }"#
    .to_string();

    let repair = CrashDoctor::auto_repair(&mut cfg, &mut dirty_json);
    assert!(repair.repaired_issues >= 1);
    let parsed: Value = serde_json::from_str(&dirty_json).expect("Trailing commas must be repaired");
    assert!(parsed.get("FFlagDebugGraphicsPreferOpenGL").is_none());
    assert_eq!(parsed.get("DFIntTaskSchedulerTargetFps"), Some(&json!(144)));
}

// ============================================================================
// F4: Full Portable Backup & Restore (`.zip`) — 5 tests
// ============================================================================

#[test]
fn t1_f04_01_backup_module_exported_and_ui_wired() {
    let sandbox_a = QolTestSandbox::with_prefix("t1_f04_01_a");
    let sandbox_b = QolTestSandbox::with_prefix("t1_f04_01_b");
    let _harness = sandbox_a.enter_in_process_harness();

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let tab6 = send_key_frame_tall(&ctx, &mut win, egui::Key::Num6, ctrl_modifiers());
    let profiles_pos = find_text_center(&tab6, "Profiles & Backups").expect("Profiles & Backups sub-tab");
    let out = click_pos_tall(&ctx, &mut win, profiles_pos);
    let rendered = extract_egui_texts(&out);
    assert!(
        rendered.contains("Export Full Backup (.zip)...")
            && rendered.contains("Import Full Backup (.zip)..."),
        "Social & Profiles -> Profiles & Backups must expose Export/Import Full Backup (.zip) UI buttons:\n{}",
        rendered
    );

    let paths_a = BackupPaths::for_sandbox_dir(&sandbox_a.oxidestrap_dir());
    let mut cfg_a = AppConfig::default();
    cfg_a.target_fps = 144;
    ProfileManager::save_profile_in(&paths_a.profiles_dir, "Comp", &cfg_a)
        .expect("save Comp profile");
    fs::write(
        &paths_a.studio_flags_file,
        r#"{"DFIntTaskSchedulerTargetFps": 120}"#,
    )
    .expect("write studio_flags.json");
    create_mod_pack(
        &paths_a.mods_dir.join("packs"),
        "Sky",
        &[("textures/sky.png", b"PNG_SKY_BACKUP")],
    );

    let mut state_a = AppState::default();
    let entry = make_history_entry(
        Some(1818),
        Some("backup-job-1"),
        Some("Backup World"),
        None,
        "128.116.10.5",
        "Ashburn, US",
        Some(24),
        1_700_000_100,
    );
    state_a.toggle_server_favorite(&entry);
    state_a.set_server_note(&entry, "Saved hub");
    state_a.server_history.push(entry.clone());

    let zip_path = sandbox_a.root().join("full_backup.zip");
    let export_sum = BackupManager::export_full_backup_in(&paths_a, &cfg_a, &state_a, &zip_path)
        .expect("export full backup");
    assert!(export_sum.profiles_count >= 1);
    assert!(export_sum.mod_files_count >= 1);
    assert!(export_sum.favorite_servers_count >= 1);
    assert!(export_sum.server_notes_count >= 1);
    assert!(export_sum.included_studio_flags);

    let paths_b = BackupPaths::for_sandbox_dir(&sandbox_b.oxidestrap_dir());
    let (restored_cfg, restored_state, import_sum) =
        BackupManager::import_full_backup_in(&paths_b, &AppConfig::default(), &zip_path)
            .expect("import full backup into sandbox_b");
    assert_eq!(restored_cfg.target_fps, 144);
    assert!(import_sum.profiles_count >= 1);
    assert!(import_sum.mod_files_count >= 1);
    assert!(import_sum.included_studio_flags);
    assert!(restored_state.is_server_favorite(&entry));
    assert_eq!(restored_state.get_server_note(&entry), Some("Saved hub"));
    assert!(paths_b.studio_flags_file.is_file());
    assert!(paths_b.profiles_dir.join("Comp.json").is_file());
    assert!(paths_b
        .mods_dir
        .join("packs")
        .join("Sky")
        .join("content")
        .join("textures")
        .join("sky.png")
        .is_file());
}

#[test]
fn t1_f04_02_portable_backup_zip_roundtrip_config_and_studio_flags() {
    let sandbox_a = QolTestSandbox::with_prefix("t1_f04_02_a");
    let sandbox_b = QolTestSandbox::with_prefix("t1_f04_02_b");

    let paths_a = BackupPaths::for_sandbox_dir(&sandbox_a.oxidestrap_dir());
    let mut cfg_a = AppConfig::default();
    cfg_a.target_fps = 144;
    cfg_a.place_profile_rules.insert(1818, "Comp".to_string());
    fs::write(
        &paths_a.studio_flags_file,
        serde_json::to_vec_pretty(&json!({
            "DFIntTaskSchedulerTargetFps": 120,
            "FFlagDebugSkyGray": "True"
        }))
        .unwrap(),
    )
    .expect("write studio_flags.json");

    let zip_path = sandbox_a.root().join("backup_cfg.zip");
    let exp = BackupManager::export_full_backup_in(&paths_a, &cfg_a, &AppState::default(), &zip_path)
        .expect("export backup");
    assert!(exp.included_studio_flags);

    let paths_b = BackupPaths::for_sandbox_dir(&sandbox_b.oxidestrap_dir());
    let (restored_cfg, _, imp) =
        BackupManager::import_full_backup_in(&paths_b, &AppConfig::default(), &zip_path)
            .expect("import backup");
    assert!(imp.included_studio_flags);
    assert_eq!(restored_cfg.target_fps, 144);
    assert_eq!(
        restored_cfg.place_profile_rules.get(&1818).map(String::as_str),
        Some("Comp")
    );

    let disk_cfg: AppConfig =
        serde_json::from_value(read_json_file(&paths_b.config_file).expect("read paths_b.config_file"))
            .expect("parse paths_b.config_file");
    assert_eq!(disk_cfg.target_fps, 144);
    assert_eq!(
        disk_cfg.place_profile_rules.get(&1818).map(String::as_str),
        Some("Comp")
    );

    let studio = read_studio_flags_stripped(&paths_b.studio_flags_file).expect("read studio_flags.json");
    assert_eq!(studio["DFIntTaskSchedulerTargetFps"], json!(120));
    assert_eq!(studio["FFlagDebugSkyGray"], json!("True"));
}

#[test]
fn t1_f04_03_portable_backup_zip_preserves_profiles_and_mod_packs() {
    let sandbox_a = QolTestSandbox::with_prefix("t1_f04_03_a");
    let sandbox_b = QolTestSandbox::with_prefix("t1_f04_03_b");

    let png_src = sandbox_a.root().join("src_sky.png");
    create_test_png(&png_src, 16, 16).expect("create test png");
    let png_bytes = fs::read(&png_src).unwrap();
    let ogg_bytes = valid_test_ogg_bytes();

    let paths_a = BackupPaths::for_sandbox_dir(&sandbox_a.oxidestrap_dir());
    let mut comp_cfg = AppConfig::default();
    comp_cfg.target_fps = 360;
    ProfileManager::save_profile_in(&paths_a.profiles_dir, "Comp", &comp_cfg)
        .expect("save Comp profile");

    create_mod_pack(
        &paths_a.mods_dir.join("packs"),
        "SkyPack",
        &[("textures/sky.png", &png_bytes)],
    );
    let sounds_dir = paths_a.mods_dir.join("content").join("sounds");
    fs::create_dir_all(&sounds_dir).unwrap();
    fs::write(sounds_dir.join("ouch.ogg"), &ogg_bytes).unwrap();
    let cs_dir = paths_a.mods_dir.join("ClientSettings");
    fs::create_dir_all(&cs_dir).unwrap();
    fs::write(cs_dir.join("ClientAppSettings.json"), br#"{"FFlagDisablePostFx":"True"}"#).unwrap();

    let zip_path = sandbox_a.root().join("backup_mods.zip");
    let exp = BackupManager::export_full_backup_in(
        &paths_a,
        &AppConfig::default(),
        &AppState::default(),
        &zip_path,
    )
    .expect("export backup");
    assert_eq!(exp.profiles_count, 1);
    assert!(exp.mod_files_count >= 3);

    let paths_b = BackupPaths::for_sandbox_dir(&sandbox_b.oxidestrap_dir());
    let (_, _, imp) = BackupManager::import_full_backup_in(&paths_b, &AppConfig::default(), &zip_path)
        .expect("import backup");
    assert_eq!(imp.profiles_count, 1);
    assert!(imp.mod_files_count >= 3);

    let profiles = ProfileManager::list_profiles_in(&sandbox_b.profiles_dir());
    assert!(profiles.contains(&"Comp".to_string()));
    let loaded_comp =
        ProfileManager::load_profile_from(&sandbox_b.profiles_dir(), "Comp", &AppConfig::default())
            .expect("load restored Comp profile");
    assert_eq!(loaded_comp.target_fps, 360);

    let (packs, _) =
        AssetModManager::scan_mod_packs_in(&sandbox_b.mod_packs_dir(), &AppConfig::default());
    assert_eq!(packs.len(), 1);
    assert_eq!(packs[0].name, "SkyPack");
    assert!(!AssetModManager::is_corrupt_placeholder(
        &sandbox_b.mods_content_dir().join("sounds").join("ouch.ogg")
    ));
    assert!(sandbox_b.mods_client_settings_dir().join("ClientAppSettings.json").is_file());
}

#[test]
fn t1_f04_04_portable_backup_zip_preserves_favorites_notes_and_history() {
    let sandbox_a = QolTestSandbox::with_prefix("t1_f04_04_a");
    let _env = sandbox_a.enter_in_process_env();
    let sandbox_b = QolTestSandbox::with_prefix("t1_f04_04_b");

    let paths_a = BackupPaths::for_sandbox_dir(&sandbox_a.oxidestrap_dir());
    let mut state_a = AppState::default();
    let entry = make_history_entry(
        Some(1818),
        Some("fav-1"),
        Some("Hub"),
        None,
        "128.116.50.10",
        "Ashburn, US",
        Some(29),
        1_700_000_100,
    );
    state_a.toggle_server_favorite(&entry);
    state_a.set_server_note(&entry, "Tournament Hub");
    state_a.server_history.push(entry.clone());

    let zip_path = sandbox_a.root().join("backup_state.zip");
    BackupManager::export_full_backup_in(&paths_a, &AppConfig::default(), &state_a, &zip_path)
        .expect("export state backup");

    let paths_b = BackupPaths::for_sandbox_dir(&sandbox_b.oxidestrap_dir());
    let (_, restored_state, imp) =
        BackupManager::import_full_backup_in(&paths_b, &AppConfig::default(), &zip_path)
            .expect("import state backup");
    assert_eq!(imp.favorite_servers_count, 1);
    assert_eq!(imp.server_notes_count, 1);
    assert_eq!(imp.server_history_count, 1);
    assert!(restored_state.is_server_favorite(&entry));
    assert_eq!(restored_state.get_server_note(&entry), Some("Tournament Hub"));
    assert_eq!(restored_state.server_history.len(), 1);
    assert_eq!(restored_state.server_history[0].place_id, Some(1818));

    let disk_state: AppState =
        serde_json::from_value(read_json_file(&paths_b.state_file).expect("read paths_b.state_file"))
            .expect("parse paths_b.state_file");
    assert!(disk_state.is_server_favorite(&entry));
    assert_eq!(disk_state.get_server_note(&entry), Some("Tournament Hub"));
    assert_eq!(disk_state.server_history.len(), 1);
}

#[test]
fn t1_f04_05_portable_backup_zip_custom_assets_integrity_and_remapping() {
    let sandbox_a = QolTestSandbox::with_prefix("t1_f04_05_a");
    let sandbox_b = QolTestSandbox::with_prefix("t1_f04_05_b");

    let custom_dir_a = sandbox_a.oxidestrap_dir().join("my_custom");
    fs::create_dir_all(&custom_dir_a).expect("create custom dir in sandbox_a");
    let cursor_src = custom_dir_a.join("cursor.png");
    create_test_png(&cursor_src, 32, 32).expect("create cursor png");
    let cursor_bytes = fs::read(&cursor_src).unwrap();

    let sound_src = custom_dir_a.join("death.ogg");
    let sound_bytes = valid_test_ogg_bytes();
    fs::write(&sound_src, &sound_bytes).expect("write death.ogg");

    let font_src = custom_dir_a.join("custom.otf");
    let font_bytes = b"OTTO_FAKE_CUSTOM_FONT_BYTES_0123456789".to_vec();
    fs::write(&font_src, &font_bytes).expect("write custom.otf");

    let mut cfg_a = AppConfig::default();
    cfg_a.sound_theme = SoundTheme::Custom;
    cfg_a.custom_cursor_path = Some(cursor_src.to_string_lossy().to_string());
    cfg_a.custom_sound_path = Some(sound_src.to_string_lossy().to_string());
    cfg_a.custom_font_path = Some(font_src.to_string_lossy().to_string());

    let paths_a = BackupPaths::for_sandbox_dir(&sandbox_a.oxidestrap_dir());
    let zip_path = sandbox_a.root().join("backup_assets.zip");
    let export_sum =
        BackupManager::export_full_backup_in(&paths_a, &cfg_a, &AppState::default(), &zip_path)
            .expect("export backup with custom assets");
    assert_eq!(export_sum.custom_assets_count, 3);

    let paths_b = BackupPaths::for_sandbox_dir(&sandbox_b.oxidestrap_dir());
    let (imported_cfg, _, import_sum) =
        BackupManager::import_full_backup_in(&paths_b, &AppConfig::default(), &zip_path)
            .expect("import backup with custom asset remapping");
    assert_eq!(import_sum.custom_assets_count, 3);

    let remapped_cursor = imported_cfg
        .custom_cursor_path
        .as_deref()
        .expect("remapped custom_cursor_path");
    let remapped_sound = imported_cfg
        .custom_sound_path
        .as_deref()
        .expect("remapped custom_sound_path");
    let remapped_font = imported_cfg
        .custom_font_path
        .as_deref()
        .expect("remapped custom_font_path");

    for remapped in [remapped_cursor, remapped_sound, remapped_font] {
        let p = Path::new(remapped);
        assert!(
            p.starts_with(&sandbox_b.oxidestrap_dir()),
            "Remapped asset {:?} must live under sandbox_b {:?}",
            p,
            sandbox_b.oxidestrap_dir()
        );
        assert!(
            !p.starts_with(&sandbox_a.oxidestrap_dir()),
            "Remapped asset {:?} must not point back to sandbox_a",
            p
        );
    }

    assert_eq!(fs::read(remapped_cursor).unwrap(), cursor_bytes);
    assert_eq!(fs::read(remapped_sound).unwrap(), sound_bytes);
    assert_eq!(fs::read(remapped_font).unwrap(), font_bytes);

    let evil_zip = sandbox_a.root().join("evil_backup.zip");
    create_zip_slip_fixture(&evil_zip, &[("../escape.txt", b"bad")], &[("config.json", b"{}")])
        .expect("create evil backup zip");
    assert!(
        BackupManager::import_full_backup_in(&paths_b, &AppConfig::default(), &evil_zip).is_err(),
        "BackupManager must reject Zip-Slip traversal payloads"
    );
}

// ============================================================================
// F5: Auto-Pin / 1-Click Rollback for Player Updates — 5 tests
// ============================================================================

#[test]
fn t1_f05_01_config_auto_pin_on_update_json_roundtrip() {
    let sandbox = QolTestSandbox::with_prefix("t1_f05_01");
    let _env = sandbox.enter_in_process_env();

    let defaults = default_config_json();
    assert_eq!(defaults.get("auto_pin_on_update"), Some(&json!(true)));
    assert_eq!(defaults.get("pinned_player_version"), Some(&Value::Null));

    let mut cfg_val = defaults;
    merge_json_fields(
        &mut cfg_val,
        &[
            ("auto_pin_on_update", json!(false)),
            ("pinned_player_version", json!("version-prev-001")),
        ],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let loaded = AppConfig::load();
    let out = serde_json::to_value(&loaded).unwrap();
    assert_json_fields(
        &out,
        &[
            ("auto_pin_on_update", json!(false)),
            ("pinned_player_version", json!("version-prev-001")),
        ],
    );
}

#[test]
fn t1_f05_02_state_previous_player_version_json_roundtrip() {
    let sandbox = QolTestSandbox::with_prefix("t1_f05_02");
    let _env = sandbox.enter_in_process_env();

    let defaults = default_state_json();
    assert_eq!(defaults.get("previous_player_version"), Some(&Value::Null));

    let mut state_val = defaults;
    merge_json_fields(
        &mut state_val,
        &[
            ("previous_player_version", json!("version-old-111")),
            ("cached_version_guid", json!("version-new-222")),
        ],
    );
    write_json_file(&Paths::state_file(), &state_val).expect("write state.json");

    let loaded = AppState::load_raw();
    loaded.save().expect("save AppState");
    let disk = read_json_file(&Paths::state_file()).expect("read state.json");
    assert_json_fields(
        &disk,
        &[
            ("previous_player_version", json!("version-old-111")),
            ("cached_version_guid", json!("version-new-222")),
        ],
    );
}

#[test]
fn t1_f05_03_pruner_preserves_studio_and_non_exe_dirs() {
    let sandbox = QolTestSandbox::with_prefix("t1_f05_03");
    let prev_dir = sandbox.create_fake_player_version("version-prev");
    let curr_dir = sandbox.create_fake_player_version("version-curr");
    let studio_dir = sandbox.roblox_versions_dir().join("RobloxStudio");
    fs::create_dir_all(&studio_dir).expect("create fake studio folder");

    let res = RobloxUpdater::prune_old_player_versions_in(
        &sandbox.roblox_versions_dir(),
        Some("version-prev"),
        Some("version-curr"),
    )
    .expect("prune_old_player_versions_in must succeed");

    assert_eq!(res, (0, 0));
    assert!(prev_dir.is_dir());
    assert!(curr_dir.is_dir());
    assert!(studio_dir.is_dir());
}

#[test]
fn t1_f05_04_updater_auto_pin_and_rollback_implementation_contract() {
    let sandbox = QolTestSandbox::with_prefix("t1_f05_04");
    let _harness = sandbox.enter_in_process_harness();

    let mut cfg = AppConfig::default();
    let mut state = AppState::default();

    assert!(
        RobloxUpdater::rollback_to_previous_player_version_in(
            &sandbox.roblox_versions_dir(),
            &mut cfg,
            &mut state,
            false
        )
        .is_err(),
        "Rollback must fail cleanly when previous_player_version is not recorded"
    );

    RobloxUpdater::record_previous_player_version_on_update(
        &mut state,
        Some("version-prev-01"),
        "version-curr-02",
        true,
    );
    assert_eq!(
        state.previous_player_version.as_deref(),
        Some("version-prev-01")
    );
    state.save().expect("save state with previous_player_version");

    let outcome = RobloxUpdater::rollback_to_previous_player_version_in(
        &sandbox.roblox_versions_dir(),
        &mut cfg,
        &mut state,
        false,
    )
    .expect("rollback with recorded previous version must return NeedsDownload");
    assert_eq!(
        outcome,
        PlayerRollbackOutcome::NeedsDownload {
            target_version: "version-prev-01".to_string()
        }
    );

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let tab7 = send_key_frame_tall(&ctx, &mut win, egui::Key::Num7, ctrl_modifiers());
    let ver_pos = find_text_center(&tab7, "Versions & Rollback").expect("Versions & Rollback sub-tab");
    let out = click_pos_tall(&ctx, &mut win, ver_pos);
    let rendered = extract_egui_texts(&out);
    assert!(
        rendered.contains("Previous Working Build:")
            && rendered.contains("version-prev-01")
            && (rendered.contains("Rollback to Previous Build")
                || rendered.contains("Re-download & Rollback")),
        "Setup & Maintenance -> Versions & Rollback must display Previous Working Build and 1-click rollback button:\n{}",
        rendered
    );
}

#[test]
fn t1_f05_05_pinned_player_version_isolated_from_studio_paths() {
    let sandbox = QolTestSandbox::with_prefix("t1_f05_05");
    let _env = sandbox.enter_in_process_env();

    let mut cfg = AppConfig::default();
    cfg.pinned_player_version = Some("version-player-pinned".to_string());
    cfg.save().expect("save config");

    let loaded = AppConfig::load();
    assert_eq!(
        loaded.pinned_player_version.as_deref(),
        Some("version-player-pinned")
    );
    assert_eq!(Paths::roblox_studio_dir(), sandbox.roblox_studio_dir());
    assert_ne!(
        Paths::roblox_studio_dir(),
        sandbox.player_version_dir("version-player-pinned")
    );
    assert_ne!(Paths::studio_flags_file(), Paths::config_file());
}

// ============================================================================
// F6: System Tray Submenus & Cache Clean — 5 tests
// ============================================================================

#[test]
fn t1_f06_01_tray_source_exposes_profile_favorites_and_clean_cache() {
    let sandbox = QolTestSandbox::with_prefix("t1_f06_01");
    let _harness = sandbox.enter_in_process_harness();

    let cfg = AppConfig::default();
    ProfileManager::save_profile_in(&sandbox.profiles_dir(), "CompSaved", &cfg)
        .expect("save CompSaved profile");

    let fav_entry = make_history_entry(
        Some(1818),
        Some("job-tray-fav"),
        Some("Speed & Obby"),
        None,
        "128.116.50.10",
        "Ashburn, US",
        Some(22),
        1_700_000_200,
    );
    let mut state = AppState::default();
    state.toggle_server_favorite(&fav_entry);
    state.server_history.push(fav_entry);

    let model =
        TrayCompanion::build_dynamic_menu_model(&cfg, &state, &ProfileManager::list_profiles());
    assert!(model.profiles.len() >= 5);
    assert_eq!(model.favorites.len(), 1);
    assert!(model.favorites[0]
        .uri
        .starts_with("roblox://experiences/start?"));
    assert!(TrayCompanion::escape_win32_menu_label(&model.favorites[0].label).contains("&&"));

    TrayCompanion::apply_profile_action(&TrayProfileAction::BuiltIn(
        BuiltInPreset::CompetitiveFps,
    ))
    .expect("apply BuiltIn CompetitiveFps via TrayCompanion");
    assert_eq!(AppConfig::load().target_fps, UNLIMITED_FPS);

    let http_dir = sandbox.roblox_dir().join("http");
    fs::create_dir_all(&http_dir).expect("create http cache dir");
    fs::write(http_dir.join("tex.bin"), vec![1u8; 256]).expect("seed cache file");
    let (res, summary) = TrayCompanion::clean_cache_with_summary(Some(&sandbox.roblox_dir()));
    assert!(res.files_deleted >= 1);
    assert!(!summary.is_empty());
}

#[test]
fn t1_f06_02_tray_switch_profile_submenu_data_sources() {
    let sandbox = QolTestSandbox::with_prefix("t1_f06_02");
    let _env = sandbox.enter_in_process_env();

    let cfg = AppConfig::default();
    ProfileManager::save_profile_in(&sandbox.profiles_dir(), "PvP", &cfg).expect("save PvP");
    ProfileManager::save_profile_in(&sandbox.profiles_dir(), "Builder", &cfg)
        .expect("save Builder");

    let listed = ProfileManager::list_profiles_in(&sandbox.profiles_dir());
    assert_eq!(listed, vec!["Builder".to_string(), "PvP".to_string()]);

    let mut preset_cfg = AppConfig::default();
    BuiltInPreset::CompetitiveFps.apply_to_config(&mut preset_cfg);
    assert_eq!(preset_cfg.target_fps, UNLIMITED_FPS);
    assert_eq!(
        preset_cfg.active_profile_name.as_deref(),
        Some("Competitive FPS")
    );
}

#[test]
fn t1_f06_03_tray_favorite_servers_submenu_join_uris_from_state() {
    let sandbox = QolTestSandbox::with_prefix("t1_f06_03");
    let _env = sandbox.enter_in_process_env();

    let mut state_val = default_state_json();
    let fav_entry = server_history_entry_json(
        Some(1818),
        Some("fav-uuid-1"),
        "128.116.50.10",
        "Dallas, US",
        Some(24),
        1_700_000_200,
    );
    merge_json_fields(
        &mut state_val,
        &[
            ("server_history", json!([fav_entry])),
            ("favorite_servers", json!(["job:fav-uuid-1"])),
        ],
    );
    write_json_file(&Paths::state_file(), &state_val).expect("write state.json");

    let loaded = AppState::load_raw();
    let entry = loaded
        .server_history
        .iter()
        .find(|e| loaded.is_server_favorite(e))
        .expect("Favorite server must be resolved from AppState");
    let uri = TrayCompanion::format_join_uri(entry.place_id.unwrap(), entry.job_id.as_deref());
    assert_eq!(
        uri,
        "roblox://experiences/start?placeId=1818&gameInstanceId=fav-uuid-1"
    );

    let parsed = LaunchParams::parse(&uri);
    assert_eq!(parsed.place_id, Some(1818));
    assert_eq!(parsed.job_id.as_deref(), Some("fav-uuid-1"));
}

#[test]
fn t1_f06_04_tray_clean_cache_purges_sandbox_cache_safely() {
    let sandbox = QolTestSandbox::with_prefix("t1_f06_04");
    let _env = sandbox.enter_in_process_env();
    let http_file = sandbox.roblox_dir().join("http").join("tex.bin");
    let dump_file = sandbox.roblox_dir().join("crash.dmp");
    let settings_file = sandbox
        .roblox_dir()
        .join("ClientSettings")
        .join("ClientAppSettings.json");

    fs::create_dir_all(http_file.parent().unwrap()).unwrap();
    fs::write(&http_file, vec![0xAA; 2048]).unwrap();
    fs::write(&dump_file, vec![0xBB; 1024]).unwrap();
    fs::write(&settings_file, br#"{"DFIntTaskSchedulerTargetFps": 240}"#).unwrap();

    let res = RobloxCleaner::clean(Some(&sandbox.roblox_dir()));
    assert!(res.files_deleted >= 2);
    assert!(!http_file.exists());
    assert!(!dump_file.exists());
    assert!(settings_file.is_file(), "Protected ClientAppSettings.json must survive");
}

#[test]
fn t1_f06_05_tray_latest_rejoin_uri_resolves_from_active_server() {
    let sandbox = QolTestSandbox::with_prefix("t1_f06_05");
    let _harness = sandbox.enter_in_process_harness();

    let active_val = active_server_state_json(
        std::process::id(),
        "InGame",
        Some("128.116.50.10"),
        Some("Chicago, US"),
        Some(31),
        Some("tray-job-99"),
        Some(4483381587),
        now_unix_secs(),
    );
    write_json_file(&Paths::server_state_file(), &active_val).expect("write active_server.json");

    let rejoin = TrayCompanion::latest_rejoin_uri();
    assert_eq!(
        rejoin.as_deref(),
        Some("roblox://experiences/start?placeId=4483381587&gameInstanceId=tray-job-99")
    );
}

// ============================================================================
// F7: Start Tray Companion with Windows — 5 tests
// ============================================================================

#[test]
fn t1_f07_01_registry_and_installer_implement_tray_startup_contract() {
    let sandbox = QolTestSandbox::with_prefix("t1_f07_01");
    let guard = IsolatedT1RegGuard::new("E2E_T1_F07_01");
    let fake_exe = sandbox.oxidestrap_dir().join("OxideStrap.exe");

    let cmd = RegistryManager::format_tray_startup_command(&fake_exe)
        .expect("format tray startup command");
    assert!(cmd.contains("--tray"));

    RegistryManager::set_tray_startup_in_subkey(&guard.subkey, &fake_exe)
        .expect("write tray startup entry into isolated HKCU test subkey");
    assert!(RegistryManager::is_tray_startup_enabled_in_subkey(&guard.subkey));
    assert_eq!(
        RegistryManager::query_tray_startup_command_in_subkey(&guard.subkey).as_deref(),
        Some(cmd.as_str())
    );

    let _harness = sandbox.enter_in_process_harness();
    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let out = send_key_frame_tall(&ctx, &mut win, egui::Key::Num8, ctrl_modifiers());
    let rendered = extract_egui_texts(&out);
    assert!(
        rendered.contains("Start Tray Companion automatically with Windows (Sign-in)"),
        "Settings & About -> App Settings & Tray must expose Windows startup toggle for Tray Companion:\n{}",
        rendered
    );
}

#[test]
fn t1_f07_02_cli_help_documents_tray_flag_and_main_handles_tray() {
    let sandbox = QolTestSandbox::with_prefix("t1_f07_02");
    let out = run_oxidestrap_cli(&sandbox, &["--help"]).expect("run --help");
    assert!(out.success);
    assert!(
        out.stdout.contains("--tray"),
        "--help output must document --tray:\n{}",
        out.stdout
    );
    assert!(
        out.stdout.contains("System Tray"),
        "--help output must document System Tray mode:\n{}",
        out.stdout
    );

    let fake_exe = sandbox.oxidestrap_dir().join("OxideStrap.exe");
    let cmd = RegistryManager::format_tray_startup_command(&fake_exe)
        .expect("format tray startup command");
    assert!(cmd.ends_with(" --tray"));

    let model = TrayCompanion::build_dynamic_menu_model(
        &AppConfig::default(),
        &AppState::default(),
        &["Comp".to_string()],
    );
    assert!(
        model.profiles.len() >= 5,
        "Tray model must include 4 built-in presets plus saved profiles, got {}",
        model.profiles.len()
    );
}

#[test]
fn t1_f07_03_registry_read_only_probe_returns_false_nonexistent() {
    let sandbox = QolTestSandbox::with_prefix("t1_f07_03");
    let fake_exe = sandbox.oxidestrap_dir().join("NonExistentOxide.exe");

    assert!(!RegistryManager::is_registered(&fake_exe));
    assert!(!RegistryManager::is_studio_registered(&fake_exe));
}

#[test]
fn t1_f07_04_config_tolerates_tray_startup_setting_roundtrip() {
    let sandbox = QolTestSandbox::with_prefix("t1_f07_04");
    let _env = sandbox.enter_in_process_env();

    write_json_file(&Paths::config_file(), &json!({"target_fps": 144}))
        .expect("write minimal config.json");
    let cfg = AppConfig::load();
    assert_eq!(cfg.target_fps, 144);

    assert_eq!(
        WINDOWS_RUN_SUBKEY,
        r"Software\Microsoft\Windows\CurrentVersion\Run"
    );
    assert_eq!(TRAY_STARTUP_VALUE_NAME, "OxideStrapTray");

    let guard = IsolatedT1RegGuard::new("E2E_T1_F07_04");
    let fake_exe = sandbox.oxidestrap_dir().join("OxideStrap.exe");
    let expected_cmd = RegistryManager::format_tray_startup_command(&fake_exe)
        .expect("format tray startup command");

    RegistryManager::set_tray_startup_in_subkey(&guard.subkey, &fake_exe)
        .expect("set isolated startup entry");
    assert!(RegistryManager::is_tray_startup_enabled_in_subkey(&guard.subkey));
    assert_eq!(
        RegistryManager::query_tray_startup_command_in_subkey(&guard.subkey).as_deref(),
        Some(expected_cmd.as_str())
    );

    let reloaded = AppConfig::load();
    assert_eq!(reloaded.target_fps, 144);
}

#[test]
fn t1_f07_05_installer_uninstall_cleans_tray_startup_contract() {
    let sandbox = QolTestSandbox::with_prefix("t1_f07_05");
    let guard = IsolatedT1RegGuard::new("E2E_T1_F07_05");
    let fake_exe = sandbox.oxidestrap_dir().join("OxideStrap.exe");

    RegistryManager::set_tray_startup_in_subkey(&guard.subkey, &fake_exe)
        .expect("seed isolated HKCU startup entry");
    assert!(RegistryManager::is_tray_startup_enabled_in_subkey(&guard.subkey));

    RegistryManager::remove_tray_startup_in_subkey(&guard.subkey)
        .expect("remove isolated HKCU startup entry");
    assert!(!RegistryManager::is_tray_startup_enabled_in_subkey(&guard.subkey));
    assert!(RegistryManager::query_tray_startup_command_in_subkey(&guard.subkey).is_none());

    // Idempotent cleanup when already absent
    RegistryManager::remove_tray_startup_in_subkey(&guard.subkey)
        .expect("idempotent second removal must succeed");
}

// ============================================================================
// F8: Per-Session Multi-Instance Controls — 5 tests
// ============================================================================

#[test]
fn t1_f08_01_multi_instance_ui_wires_focus_copy_close_per_session() {
    let sandbox = QolTestSandbox::with_prefix("t1_f08_01");
    let _harness = sandbox.enter_in_process_harness();
    let child = BenignChildGuard::spawn_idle();

    let pid_self = std::process::id();
    let pid_child = child.pid();
    let now = now_unix_secs();

    set_mock_roblox_pids(Some(vec![pid_self, pid_child]));

    let state_json = json!({
        "pid": pid_self,
        "ip": "128.116.10.1",
        "location": "Ashburn, US",
        "ping_ms": 25,
        "job_id": "job-a",
        "place_id": 1818,
        "status": "InGame",
        "updated_at": now,
        "sessions": {
            pid_self.to_string(): {
                "pid": pid_self,
                "username": "PlayerOne",
                "user_id": 1001,
                "username_verified": true,
                "server_ip": "128.116.10.1",
                "server_location": "Ashburn, US",
                "ping_ms": 25,
                "job_id": "job-a",
                "place_id": 1818,
                "status": "InGame",
                "updated_at": now,
                "log_file": null
            },
            pid_child.to_string(): {
                "pid": pid_child,
                "username": "PlayerTwo",
                "user_id": 1002,
                "username_verified": true,
                "server_ip": "128.116.20.2",
                "server_location": "Tokyo, JP",
                "ping_ms": 48,
                "job_id": "job-b",
                "place_id": 286090429u64,
                "status": "InGame",
                "updated_at": now,
                "log_file": null
            }
        }
    });
    write_json_file(&Paths::server_state_file(), &state_json).expect("write active_server.json");

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let out = send_key_frame_tall(&ctx, &mut win, egui::Key::Num1, ctrl_modifiers());
    let rendered = extract_egui_texts(&out);

    // Dashboard renders pure info-only stacked HUD cards with @username labels and ZERO session buttons
    assert!(
        rendered.contains("@PlayerOne")
            && rendered.contains("@PlayerTwo")
            && !rendered.contains("Focus Window")
            && !rendered.contains("Copy Server Link")
            && !rendered.contains("Close This Session")
            && !rendered.contains("Rejoin Last Server"),
        "Dashboard must render info-only multi-session cards (@PlayerOne/@PlayerTwo) without removed action buttons:\n{}",
        rendered
    );
    assert!(
        count_dashboard_hud_card_images(&out) >= 2,
        "Dashboard must render 2 stacked info-only active server HUD card images"
    );

    let active_before = ActiveServerState::get_active_sessions();
    assert_eq!(active_before.len(), 2);
    assert_eq!(
        TrayCompanion::format_join_uri(1818, Some("job-a")),
        "roblox://experiences/start?placeId=1818&gameInstanceId=job-a"
    );
    assert_eq!(
        TrayCompanion::format_join_uri(286090429, Some("job-b")),
        "roblox://experiences/start?placeId=286090429&gameInstanceId=job-b"
    );

    assert!(!focus_window_by_pid(pid_child));
    assert!(close_session_by_pid(pid_child));

    let remaining = ActiveServerState::get_active_sessions();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].pid, pid_self);
}

#[test]
fn t1_f08_02_active_server_state_multi_pid_sessions_load_and_sort() {
    let sandbox = QolTestSandbox::with_prefix("t1_f08_02");
    let _env = sandbox.enter_in_process_env();
    let child = BenignChildGuard::spawn_idle();

    let pid_self = std::process::id();
    let pid_child = child.pid();
    let now = now_unix_secs();

    let state_json = json!({
        "pid": pid_self,
        "ip": "128.116.10.1",
        "location": "Ashburn, US",
        "ping_ms": 25,
        "job_id": "job-session-a",
        "place_id": 1818,
        "status": "InGame",
        "updated_at": now,
        "sessions": {
            pid_self.to_string(): {
                "pid": pid_self,
                "username": "PlayerOne",
                "user_id": 1001,
                "username_verified": true,
                "server_ip": "128.116.10.1",
                "server_location": "Ashburn, US",
                "ping_ms": 25,
                "job_id": "job-session-a",
                "place_id": 1818,
                "status": "InGame",
                "updated_at": now,
                "log_file": null
            },
            pid_child.to_string(): {
                "pid": pid_child,
                "username": "PlayerTwo",
                "user_id": 1002,
                "username_verified": true,
                "server_ip": "128.116.20.2",
                "server_location": "Tokyo, JP",
                "ping_ms": 48,
                "job_id": "job-session-b",
                "place_id": 4483381587u64,
                "status": "InGame",
                "updated_at": now,
                "log_file": null
            }
        }
    });
    write_json_file(&Paths::server_state_file(), &state_json).expect("write active_server.json");

    let sessions = ActiveServerState::get_active_sessions();
    assert_eq!(sessions.len(), 2, "Expected 2 live sessions, got {:?}", sessions);
    assert!(sessions[0].pid < sessions[1].pid, "Sessions must be sorted ascending by PID");
    assert!(sessions.iter().all(|s| s.status == ServerStatus::InGame));
    assert!(sessions.iter().any(|s| s.pid == pid_self && s.place_id == Some(1818)));
    assert!(sessions.iter().any(|s| s.pid == pid_child && s.place_id == Some(4483381587)));
}

#[test]
fn t1_f08_03_targeted_remove_session_preserves_other_session() {
    let sandbox = QolTestSandbox::with_prefix("t1_f08_03");
    let _env = sandbox.enter_in_process_env();
    let child = BenignChildGuard::spawn_idle();

    let pid_self = std::process::id();
    let pid_child = child.pid();
    let now = now_unix_secs();

    let state_json = json!({
        "pid": pid_self,
        "status": "InGame",
        "updated_at": now,
        "sessions": {
            pid_self.to_string(): {
                "pid": pid_self,
                "server_ip": "128.116.10.1",
                "server_location": "Chicago, US",
                "ping_ms": 20,
                "job_id": "job-keep",
                "place_id": 1818,
                "status": "InGame",
                "updated_at": now
            },
            pid_child.to_string(): {
                "pid": pid_child,
                "server_ip": "128.116.20.2",
                "server_location": "London, UK",
                "ping_ms": 60,
                "job_id": "job-close",
                "place_id": 4483381587u64,
                "status": "InGame",
                "updated_at": now
            }
        }
    });
    write_json_file(&Paths::server_state_file(), &state_json).expect("write active_server.json");

    ActiveServerState::remove_session(pid_child);
    let remaining = ActiveServerState::get_active_sessions();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].pid, pid_self);
    assert_eq!(remaining[0].job_id.as_deref(), Some("job-keep"));
    assert!(read_json_file(&Paths::server_state_file()).is_ok());
}

#[test]
fn t1_f08_04_per_session_targeted_termination_honors_safety_guard() {
    let sandbox = QolTestSandbox::with_prefix("t1_f08_04");
    let _pg = sandbox.enter_process_guard();

    set_mock_roblox_pids(Some(vec![111_001, 111_002]));
    assert!(terminate_process_by_pid(111_001, 0));
    assert_eq!(find_roblox_pids(), vec![111_002]);
    assert!(!terminate_process_by_pid(999_999, 0));
}

#[test]
fn t1_f08_05_per_session_copy_server_link_formats_valid_deeplink() {
    let _sandbox = QolTestSandbox::with_prefix("t1_f08_05");
    let link = TrayCompanion::format_join_uri(1818, Some("sess-job-uuid"));
    assert_eq!(
        link,
        "roblox://experiences/start?placeId=1818&gameInstanceId=sess-job-uuid"
    );

    let parsed = LaunchParams::parse(&link);
    assert_eq!(parsed.place_id, Some(1818));
    assert_eq!(parsed.job_id.as_deref(), Some("sess-job-uuid"));
}

// ============================================================================
// F9: Window Position, Size & Startup Tab Persistence — 5 tests
// ============================================================================

#[test]
fn t1_f09_01_config_window_geometry_fields_default_and_roundtrip() {
    let sandbox = QolTestSandbox::with_prefix("t1_f09_01");
    let _env = sandbox.enter_in_process_env();

    let defaults = default_config_json();
    for key in ["window_x", "window_y", "window_width", "window_height"] {
        assert!(
            defaults.get(key).is_some(),
            "AppConfig default JSON must define '{}'",
            key
        );
    }

    let mut cfg_val = defaults;
    merge_json_fields(
        &mut cfg_val,
        &[
            ("window_x", json!(160.0)),
            ("window_y", json!(90.0)),
            ("window_width", json!(1024.0)),
            ("window_height", json!(720.0)),
        ],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let loaded = AppConfig::load();
    let out = serde_json::to_value(&loaded).unwrap();
    assert_json_fields(
        &out,
        &[
            ("window_x", json!(160.0)),
            ("window_y", json!(90.0)),
            ("window_width", json!(1024.0)),
            ("window_height", json!(720.0)),
        ],
    );
}

#[test]
fn t1_f09_02_config_startup_tab_persistence_roundtrip() {
    let sandbox = QolTestSandbox::with_prefix("t1_f09_02");
    let _env = sandbox.enter_in_process_env();

    let mut cfg_val = default_config_json();
    assert!(
        configure_fastflags_startup_tab_json(&mut cfg_val),
        "AppConfig default JSON must define 'startup_tab' or 'last_active_tab'"
    );
    merge_json_fields(&mut cfg_val, &[("target_fps", json!(165))]);
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let loaded = AppConfig::load();
    assert_eq!(
        loaded.target_fps, 165,
        "AppConfig::load must not quarantine config.json when persisting startup/last_active tab"
    );
    let out = serde_json::to_value(&loaded).unwrap();
    let tab_ok = out.get("startup_tab") == Some(&json!("FastFlags"))
        || out.get("last_active_tab") == Some(&json!("FastFlags"));
    assert!(
        tab_ok,
        "Expected startup_tab or last_active_tab to persist 'FastFlags', got: {:?}",
        out
    );
}

#[test]
fn t1_f09_03_legacy_config_without_window_fields_loads_with_defaults() {
    let sandbox = QolTestSandbox::with_prefix("t1_f09_03");
    let _env = sandbox.enter_in_process_env();

    write_json_file(&Paths::config_file(), &json!({"target_fps": 144}))
        .expect("write legacy config.json");
    let loaded = AppConfig::load();
    assert_eq!(loaded.target_fps, 144);

    let out = serde_json::to_value(&loaded).unwrap();
    assert!(out.get("window_x").is_some());
    assert!(out.get("window_y").is_some());
    assert!(out.get("window_width").is_some());
    assert!(out.get("window_height").is_some());
    assert!(out.get("startup_tab").is_some() || out.get("last_active_tab").is_some());
}

#[test]
fn t1_f09_04_main_window_applies_startup_tab_on_headless_render() {
    let sandbox = QolTestSandbox::with_prefix("t1_f09_04");
    let _harness = sandbox.enter_in_process_harness();

    let mut cfg_val = default_config_json();
    assert!(
        configure_fastflags_startup_tab_json(&mut cfg_val),
        "AppConfig default JSON must define 'startup_tab' or 'last_active_tab'"
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let out = run_window_frame(&ctx, &mut win, Vec::new(), egui::Modifiers::NONE);
    let rendered = extract_egui_texts(&out);

    assert!(
        rendered.contains("Performance & FastFlags"),
        "Expected frame-1 startup tab to render Performance & FastFlags heading, got:\n{}",
        rendered
    );
}

#[test]
fn t1_f09_05_window_geometry_restores_and_filters_minimized_rects() {
    assert_eq!(
        MainWindow::sanitize_captured_window_geometry(-32000.0, -32000.0, 160.0, 28.0),
        None
    );
    assert_eq!(
        MainWindow::sanitize_captured_window_geometry(-10000.0, -10000.0, 1020.0, 740.0),
        None
    );
    assert_eq!(
        MainWindow::sanitize_captured_window_geometry(120.0, 80.0, 1100.0, 800.0),
        Some((120.0, 80.0, 1100.0, 800.0))
    );

    let bounds = [(0.0, 0.0, 1920.0, 1080.0)];
    let valid_cfg = AppConfig {
        window_x: Some(120.0),
        window_y: Some(80.0),
        window_width: Some(1100.0),
        window_height: Some(800.0),
        ..Default::default()
    };
    assert_eq!(
        MainWindow::resolve_restored_window_geometry_in_bounds(&valid_cfg, 1920.0, 1080.0, &bounds),
        (120.0, 80.0, 1100.0, 800.0)
    );

    for bad_x in [-32000.0_f32, 4000.0_f32] {
        let bad_cfg = AppConfig {
            window_x: Some(bad_x),
            window_y: Some(if bad_x < 0.0 { -32000.0 } else { 100.0 }),
            window_width: Some(900.0),
            window_height: Some(680.0),
            ..Default::default()
        };
        let (rx, ry, rw, rh) = MainWindow::resolve_restored_window_geometry_in_bounds(
            &bad_cfg, 1920.0, 1080.0, &bounds,
        );
        assert!(
            rx >= 0.0 && rx < 1920.0 && ry >= 0.0 && ry < 1080.0 && rw >= 640.0 && rh >= 440.0,
            "Offscreen/minimized geometry ({}) must reset inside primary work rect: ({}, {}, {}, {})",
            bad_x,
            rx,
            ry,
            rw,
            rh
        );
    }
}

// ============================================================================
// F10: UI Scale & Compact Density Mode — 5 tests
// ============================================================================

#[test]
fn t1_f10_01_config_ui_scale_and_compact_density_roundtrip() {
    let sandbox = QolTestSandbox::with_prefix("t1_f10_01");
    let _env = sandbox.enter_in_process_env();

    let defaults = default_config_json();
    assert_eq!(defaults.get("ui_scale"), Some(&json!(1.0)));
    assert_eq!(defaults.get("compact_density"), Some(&json!(false)));

    let mut cfg_val = defaults;
    merge_json_fields(
        &mut cfg_val,
        &[("ui_scale", json!(1.15)), ("compact_density", json!(true))],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let loaded = AppConfig::load();
    let out = serde_json::to_value(&loaded).unwrap();
    let scale = out["ui_scale"].as_f64().expect("ui_scale f64");
    assert!((scale - 1.15).abs() < 1e-5);
    assert_eq!(out["compact_density"], json!(true));
}

#[test]
fn t1_f10_02_config_ui_scale_all_supported_presets_roundtrip() {
    let sandbox = QolTestSandbox::with_prefix("t1_f10_02");
    let _env = sandbox.enter_in_process_env();

    for preset in [0.90_f64, 1.00, 1.15, 1.25] {
        let mut cfg_val = default_config_json();
        merge_json_fields(&mut cfg_val, &[("ui_scale", json!(preset))]);
        write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

        let loaded = AppConfig::load();
        let out = serde_json::to_value(&loaded).unwrap();
        let got = out["ui_scale"].as_f64().expect("ui_scale f64");
        assert!(
            (got - preset).abs() < 1e-5,
            "ui_scale preset {} failed round-trip: got {}",
            preset,
            got
        );
    }
}

#[test]
fn t1_f10_03_compact_density_tightens_egui_spacing_headlessly() {
    let sandbox = QolTestSandbox::with_prefix("t1_f10_03");
    let _harness = sandbox.enter_in_process_harness();

    let mut normal_val = default_config_json();
    merge_json_fields(&mut normal_val, &[("compact_density", json!(false))]);
    write_json_file(&Paths::config_file(), &normal_val).unwrap();
    let ctx_normal = create_headless_ctx();
    let mut win_normal = MainWindow::new();
    let _ = run_window_frame(&ctx_normal, &mut win_normal, Vec::new(), egui::Modifiers::NONE);
    let normal_spacing = ctx_normal.style().spacing.clone();

    let mut compact_val = default_config_json();
    merge_json_fields(&mut compact_val, &[("compact_density", json!(true))]);
    write_json_file(&Paths::config_file(), &compact_val).unwrap();
    let ctx_compact = create_headless_ctx();
    let mut win_compact = MainWindow::new();
    let _ = run_window_frame(&ctx_compact, &mut win_compact, Vec::new(), egui::Modifiers::NONE);
    let compact_spacing = ctx_compact.style().spacing.clone();

    assert!(
        compact_spacing.item_spacing.y < normal_spacing.item_spacing.y
            || compact_spacing.button_padding.y < normal_spacing.button_padding.y,
        "Compact density must reduce item_spacing.y ({} vs {}) or button_padding.y ({} vs {})",
        compact_spacing.item_spacing.y,
        normal_spacing.item_spacing.y,
        compact_spacing.button_padding.y,
        normal_spacing.button_padding.y
    );
}

#[test]
fn t1_f10_04_ui_scale_increases_effective_scale_headlessly() {
    let sandbox = QolTestSandbox::with_prefix("t1_f10_04");
    let _harness = sandbox.enter_in_process_harness();

    let mut base_val = default_config_json();
    merge_json_fields(&mut base_val, &[("ui_scale", json!(1.0))]);
    write_json_file(&Paths::config_file(), &base_val).unwrap();
    let ctx_base = create_headless_ctx();
    let mut win_base = MainWindow::new();
    let _ = run_window_frame(&ctx_base, &mut win_base, Vec::new(), egui::Modifiers::NONE);
    let base_zoom = ctx_base.zoom_factor();
    let base_ppp = ctx_base.pixels_per_point();
    let base_body = ctx_base
        .style()
        .text_styles
        .get(&egui::TextStyle::Body)
        .map(|f| f.size)
        .unwrap_or(14.0);

    let mut scaled_val = default_config_json();
    merge_json_fields(&mut scaled_val, &[("ui_scale", json!(1.25))]);
    write_json_file(&Paths::config_file(), &scaled_val).unwrap();
    let ctx_scaled = create_headless_ctx();
    let mut win_scaled = MainWindow::new();
    let _ = run_window_frame(&ctx_scaled, &mut win_scaled, Vec::new(), egui::Modifiers::NONE);
    let scaled_zoom = ctx_scaled.zoom_factor();
    let scaled_ppp = ctx_scaled.pixels_per_point();
    let scaled_body = ctx_scaled
        .style()
        .text_styles
        .get(&egui::TextStyle::Body)
        .map(|f| f.size)
        .unwrap_or(14.0);

    assert!(
        scaled_zoom > base_zoom || scaled_ppp > base_ppp || scaled_body > base_body,
        "125% ui_scale must increase zoom ({} vs {}), ppp ({} vs {}), or body font ({} vs {})",
        scaled_zoom,
        base_zoom,
        scaled_ppp,
        base_ppp,
        scaled_body,
        base_body
    );
}

#[test]
fn t1_f10_05_themes_panel_exposes_scale_and_compact_controls() {
    let sandbox = QolTestSandbox::with_prefix("t1_f10_05");
    let _harness = sandbox.enter_in_process_harness();

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[("ui_scale", json!(1.25)), ("compact_density", json!(true))],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let out = send_key_frame(&ctx, &mut win, egui::Key::Num8, ctrl_modifiers());
    let rendered = extract_egui_texts(&out);

    for expected in ["90%", "100%", "115%", "125%"] {
        assert!(
            rendered.contains(expected),
            "Settings & About -> App Settings & Tray must render UI scale preset '{}'",
            expected
        );
    }
    assert!(
        rendered.to_ascii_lowercase().contains("compact"),
        "Settings & About -> App Settings & Tray must render Compact Density control"
    );
    assert!(
        (ctx.zoom_factor() - 1.25).abs() < 0.01,
        "Expected ctx.zoom_factor() == 1.25, got {}",
        ctx.zoom_factor()
    );
    assert_eq!(ctx.style().spacing.window_margin, egui::Margin::same(4.0));
}

// ============================================================================
// F11: Global Tab & Action Hotkeys — 5 tests
// ============================================================================

#[test]
fn t1_f11_01_ctrl_1_through_8_switches_all_eight_tabs_headlessly() {
    let sandbox = QolTestSandbox::with_prefix("t1_f11_01");
    let _harness = sandbox.enter_in_process_harness();

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();

    let tab_checks = [
        (egui::Key::Num2, "Performance & FastFlags"),
        (egui::Key::Num3, "Console & Crashes"),
        (egui::Key::Num4, "Mods & Assets"),
        (egui::Key::Num5, "Active Theme:"),
        (egui::Key::Num6, "Social & Profiles"),
        (egui::Key::Num7, "Setup & Maintenance"),
        (egui::Key::Num8, "Settings & About"),
        (egui::Key::Num1, "System & Launch Overview"),
    ];

    for (key, expected_heading) in tab_checks {
        let out = send_key_frame(&ctx, &mut win, key, ctrl_modifiers());
        let txt = extract_egui_texts(&out);
        assert!(
            txt.contains(expected_heading),
            "Pressing Ctrl+{:?} did not render expected tab heading '{}'",
            key,
            expected_heading
        );
    }
}

#[test]
fn t1_f11_02_f1_shortcuts_modal_displays_ctrl_shift_l_and_hotkeys() {
    let sandbox = QolTestSandbox::with_prefix("t1_f11_02");
    let _harness = sandbox.enter_in_process_harness();

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let out = send_key_frame(&ctx, &mut win, egui::Key::F1, egui::Modifiers::NONE);
    let txt = extract_egui_texts(&out);

    assert!(txt.contains("Keyboard Shortcuts & Tips (F1)"));
    assert!(txt.contains("Ctrl + 1 .. 8"));
    assert!(txt.contains("Ctrl + F"));
    assert!(txt.contains("Ctrl + K"));
    assert!(
        txt.contains("Ctrl + Shift + L") || txt.contains("Ctrl+Shift+L"),
        "F1 shortcuts modal must document Ctrl+Shift+L launch hotkey, got:\n{}",
        txt
    );
}

#[test]
fn t1_f11_03_ctrl_k_opens_command_palette_and_filters_actions() {
    let sandbox = QolTestSandbox::with_prefix("t1_f11_03");
    let _harness = sandbox.enter_in_process_harness();

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let out = send_key_frame(&ctx, &mut win, egui::Key::K, ctrl_modifiers());
    let txt = extract_egui_texts(&out);
    assert!(txt.contains("Quick Command & Settings Palette"));

    assert!(!filter_palette_indices("launch").is_empty());
    assert!(!filter_palette_indices("themes").is_empty());
}

#[test]
fn t1_f11_04_ctrl_f_focuses_search_or_palette_across_tabs() {
    let sandbox = QolTestSandbox::with_prefix("t1_f11_04");
    let _harness = sandbox.enter_in_process_harness();

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();

    // Switch to Developer Console (Ctrl+3) where Ctrl+F focuses the search box
    let _ = send_key_frame(&ctx, &mut win, egui::Key::Num3, ctrl_modifiers());
    let _ = send_key_frame(&ctx, &mut win, egui::Key::F, ctrl_modifiers());
    assert!(
        ctx.memory(|m| m.focused()).is_some(),
        "Ctrl+F on Developer Console tab must focus search input"
    );

    // Switch to Themes (Ctrl+5, no tab search box) where Ctrl+F opens Command Palette
    let _ = send_key_frame(&ctx, &mut win, egui::Key::Num5, ctrl_modifiers());
    let out = send_key_frame(&ctx, &mut win, egui::Key::F, ctrl_modifiers());
    let txt = extract_egui_texts(&out);
    assert!(
        txt.contains("Quick Command & Settings Palette"),
        "Ctrl+F on Themes tab must open Command Palette fallback"
    );
}

#[test]
fn t1_f11_05_ctrl_shift_l_launch_hotkey_wired_in_command_palette() {
    let sandbox = QolTestSandbox::with_prefix("t1_f11_05");
    let _harness = sandbox.enter_in_process_harness();

    AppConfig::default().save().expect("save clean config");

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();

    let _ = send_key_frame(&ctx, &mut win, egui::Key::K, ctrl_modifiers());
    let _ = run_window_frame(
        &ctx,
        &mut win,
        vec![egui::Event::Text("launch".to_string())],
        egui::Modifiers::NONE,
    );
    let palette_out = run_window_frame(&ctx, &mut win, Vec::new(), egui::Modifiers::NONE);
    let palette_txt = extract_egui_texts(&palette_out);
    assert!(
        palette_txt.contains("Action: Launch Roblox Client (Ctrl+Shift+L)"),
        "Command Palette must list Ctrl+Shift+L launch action:\n{}",
        palette_txt
    );

    let _ = send_key_frame(&ctx, &mut win, egui::Key::Escape, egui::Modifiers::NONE);
    let help_out = send_key_frame(&ctx, &mut win, egui::Key::F1, egui::Modifiers::NONE);
    let help_txt = extract_egui_texts(&help_out);
    assert!(
        help_txt.contains("Ctrl + Shift + L"),
        "F1 shortcuts modal must document Ctrl + Shift + L:\n{}",
        help_txt
    );

    let _ = send_key_frame(&ctx, &mut win, egui::Key::Escape, egui::Modifiers::NONE);
    let ctrl_shift = egui::Modifiers {
        ctrl: true,
        command: true,
        shift: true,
        ..Default::default()
    };
    let launch_out = send_key_frame(&ctx, &mut win, egui::Key::L, ctrl_shift);
    let rendered = extract_egui_texts(&launch_out);
    if OsInfo::detect().is_roblox_supported() {
        assert!(
            rendered.contains("Roblox loader started! (test harness)"),
            "Ctrl+Shift+L must invoke launch_roblox() via test harness:\n{}",
            rendered
        );
    }
    assert!(find_roblox_pids().is_empty());
}

// ============================================================================
// F12: Unified FastFlags Search Bar — 5 tests
// ============================================================================

#[test]
fn t1_f12_01_catalog_search_case_insensitive_matches_name_category_and_desc() {
    let _sandbox = QolTestSandbox::with_prefix("t1_f12_01");
    let fps_lower = FlagCatalog::search("fps");
    let fps_upper = FlagCatalog::search("FPS");
    assert!(!fps_lower.is_empty());
    assert_eq!(fps_lower.len(), fps_upper.len());
    assert!(fps_lower.iter().any(|f| f.name == "DFIntTaskSchedulerTargetFps"));

    let vulkan = FlagCatalog::search("vulkan");
    assert!(vulkan.iter().any(|f| f.name == "FFlagDebugGraphicsPreferVulkan"));

    let lighting = FlagCatalog::search("Lighting");
    assert!(!lighting.is_empty());
}

#[test]
fn t1_f12_02_filter_state_combines_query_category_and_scope() {
    let _sandbox = QolTestSandbox::with_prefix("t1_f12_02");
    let curated = OnlineFlagCatalog::fallback_curated();
    assert!(!curated.is_empty());

    let mut filter = FastFlagFilterState::default();
    filter.update_if_needed(&curated, "fps", Some(FlagCategory::Performance), None);
    let narrowed_len = filter.matching_indices.len();
    assert!(narrowed_len > 0 && narrowed_len < curated.len());

    filter.update_if_needed(&curated, "", None, None);
    assert_eq!(filter.matching_indices.len(), curated.len());
}

#[test]
fn t1_f12_03_engineering_presets_searchable_and_apply_to_json() {
    let _sandbox = QolTestSandbox::with_prefix("t1_f12_03");

    let wireframe_hits: Vec<_> = ENGINEERING_PRESETS
        .iter()
        .filter(|p| {
            p.name.to_ascii_lowercase().contains("wireframe")
                || p.description.to_ascii_lowercase().contains("wireframe")
        })
        .collect();
    assert_eq!(wireframe_hits.len(), 1);
    assert_eq!(wireframe_hits[0].id, PRESET_WIREFRAME);

    let micro_hits: Vec<_> = ENGINEERING_PRESETS
        .iter()
        .filter(|p| p.name.to_ascii_lowercase().contains("microprofiler"))
        .collect();
    assert_eq!(micro_hits.len(), 1);
    assert_eq!(micro_hits[0].id, PRESET_MICROPROFILER);

    let after_wire = apply_preset_to_json("{}", PRESET_WIREFRAME).expect("apply wireframe");
    let after_both = apply_preset_to_json(&after_wire, PRESET_MICROPROFILER).expect("apply microprofiler");
    assert!(is_preset_applied_to_json(&after_both, PRESET_WIREFRAME));
    assert!(is_preset_applied_to_json(&after_both, PRESET_MICROPROFILER));

    let parsed: Value = serde_json::from_str(&after_both).unwrap();
    assert_eq!(parsed["FIntMicroprofilerWebServerPort"], json!(1338));
}

#[test]
fn t1_f12_04_cached_catalog_roundtrip_and_query_filtering() {
    let sandbox = QolTestSandbox::with_prefix("t1_f12_04");
    let cache_path = sandbox.oxidestrap_dir().join("catalog_cache.json");

    let flags = vec![
        OnlineFlagItem {
            name: "DFIntTaskSchedulerTargetFps".to_string(),
            category: FlagCategory::Performance,
            scope: FlagScope::Shared,
            description: "Target FPS limit".to_string(),
            default_val_str: "144".to_string(),
            flag_type: "Int".to_string(),
        },
        OnlineFlagItem {
            name: "FFlagStudioRibbonV2".to_string(),
            category: FlagCategory::Debug,
            scope: FlagScope::Studio,
            description: "Studio Ribbon bar".to_string(),
            default_val_str: "True".to_string(),
            flag_type: "Bool".to_string(),
        },
        OnlineFlagItem {
            name: "FFlagPlayerVoiceHud".to_string(),
            category: FlagCategory::Audio,
            scope: FlagScope::Player,
            description: "Player voice indicator".to_string(),
            default_val_str: "True".to_string(),
            flag_type: "Bool".to_string(),
        },
    ];
    let cache = FastFlagCatalogCache {
        version: 2,
        last_synced_utc: "2026-12-02T00:00:00Z".to_string(),
        total_count: flags.len(),
        sources: vec!["PCDesktopClient".to_string(), "PCStudioApp".to_string()],
        flags,
    };

    OnlineFlagCatalog::save_cache_to_path(&cache, &cache_path).expect("save cache");
    let loaded = OnlineFlagCatalog::load_cache_from_path(&cache_path).expect("load cache");
    assert_eq!(loaded.len(), 3);

    let mut filter = FastFlagFilterState::default();
    filter.update_if_needed(&loaded, "Studio", None, Some(FlagScope::Studio));
    assert_eq!(filter.matching_indices.len(), 1);
    assert_eq!(loaded[filter.matching_indices[0]].name, "FFlagStudioRibbonV2");
}

#[test]
fn t1_f12_05_section_classification_and_apply_to_fake_version() {
    let sandbox = QolTestSandbox::with_prefix("t1_f12_05");
    let _harness = sandbox.enter_in_process_harness();
    assert_eq!(
        FastFlagManager::classify_flag_section("DFIntTaskSchedulerTargetFps"),
        FlagSection::FpsAndRefresh
    );
    assert_eq!(
        FastFlagManager::classify_flag_section("DFIntRakNetResendBufferArrayLength"),
        FlagSection::NetworkAndReplication
    );
    assert_eq!(
        FastFlagManager::classify_flag_section("FFlagDebugGraphicsPreferVulkan"),
        FlagSection::GraphicsAndRendering
    );
    assert_eq!(
        FastFlagManager::classify_flag_section("FFlagDisablePostFx"),
        FlagSection::LightingAndPostFx
    );

    let ver_dir = sandbox.create_fake_player_version("version-f12-001");
    let mut cfg = AppConfig::default();
    cfg.target_fps = 240;
    cfg.disable_post_fx = true;
    FastFlagManager::apply_to_version(&ver_dir, &cfg).expect("apply flags");

    let raw = fs::read_to_string(ver_dir.join("ClientSettings").join("ClientAppSettings.json"))
        .expect("read settings");
    let counts = FastFlagManager::count_flags_by_section(&raw);
    assert!(counts.len() >= 2, "Expected categorized flags across multiple sections");

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let ff_out = send_key_frame_tall(&ctx, &mut win, egui::Key::Num2, ctrl_modifiers());
    assert!(
        extract_egui_texts(&ff_out).contains("Unified FastFlags Search:"),
        "FastFlags tab must render Unified FastFlags Search bar"
    );

    let _ = send_key_frame_tall(&ctx, &mut win, egui::Key::F, ctrl_modifiers());
    let _ = run_window_frame_with_size(
        &ctx,
        &mut win,
        vec![egui::Event::Text("Wireframe".to_string())],
        egui::Modifiers::NONE,
        egui::vec2(1280.0, 2600.0),
    );
    let search_out = run_window_frame_with_size(
        &ctx,
        &mut win,
        Vec::new(),
        egui::Modifiers::NONE,
        egui::vec2(1280.0, 2600.0),
    );
    let rendered = extract_egui_texts(&search_out);
    assert!(
        rendered.contains("Wireframe") && rendered.contains("Clear"),
        "Unified search for 'Wireframe' must filter presets and display Clear button:\n{}",
        rendered
    );
}

// ============================================================================
// F13: FastFlags JSON Undo/Redo & Import Diff Preview — 5 tests
// ============================================================================

#[test]
fn t1_f13_01_import_flat_json_merges_and_preserves_existing_flags() {
    let _sandbox = QolTestSandbox::with_prefix("t1_f13_01");
    let base = r#"{"DFIntTaskSchedulerTargetFps": 144, "FFlagExistingKeep": "True"}"#;
    let imported = r#"{"DFIntTaskSchedulerTargetFps": 240, "FFlagNewAdded": "True"}"#;

    let (merged, count) =
        FastFlagManager::append_flags_from_json(base, imported).expect("merge flat json");
    assert_eq!(count, 2);

    let map: serde_json::Map<String, Value> = serde_json::from_str(&merged).unwrap();
    assert_eq!(map["DFIntTaskSchedulerTargetFps"], json!(240));
    assert_eq!(map["FFlagNewAdded"], json!("True"));
    assert_eq!(map["FFlagExistingKeep"], json!("True"));
}

#[test]
fn t1_f13_02_import_nested_client_app_settings_unpacks_cleanly() {
    let _sandbox = QolTestSandbox::with_prefix("t1_f13_02");
    let nested = r#"{
        "ClientAppSettings": {
            "FFlagDisablePostFx": "True",
            "DFIntTaskSchedulerTargetFps": 165
        }
    }"#;

    let (merged, count) =
        FastFlagManager::append_flags_from_json("{}", nested).expect("unpack ClientAppSettings");
    assert_eq!(count, 2);

    let map: serde_json::Map<String, Value> = serde_json::from_str(&merged).unwrap();
    assert!(map.get("ClientAppSettings").is_none());
    assert_eq!(map["FFlagDisablePostFx"], json!("True"));
    assert_eq!(map["DFIntTaskSchedulerTargetFps"], json!(165));
}

#[test]
fn t1_f13_03_import_from_file_with_comments_computes_key_diff() {
    let sandbox = QolTestSandbox::with_prefix("t1_f13_03");
    let import_path = sandbox.root().join("import_with_comments.json");
    fs::write(
        &import_path,
        "// User Preset Import\n{\n  \"DFIntTaskSchedulerTargetFps\": 360,\n  \"FFlagAddedFlag\": \"True\"\n}\n",
    )
    .unwrap();

    let before_json = r#"{"DFIntTaskSchedulerTargetFps": 144, "FFlagOnlyBefore": "False"}"#;
    let (after_json, count) =
        FastFlagManager::append_flags_from_file(before_json, &import_path).expect("import file");
    assert_eq!(count, 2);

    let before_map: BTreeMap<String, Value> = serde_json::from_str(before_json).unwrap();
    let after_map: BTreeMap<String, Value> = serde_json::from_str(&after_json).unwrap();

    let added: Vec<_> = after_map
        .keys()
        .filter(|k| !before_map.contains_key(*k))
        .cloned()
        .collect();
    let modified: Vec<_> = after_map
        .iter()
        .filter(|(k, v)| before_map.get(*k).map_or(false, |bv| bv != *v))
        .map(|(k, _)| k.clone())
        .collect();

    assert_eq!(added, vec!["FFlagAddedFlag".to_string()]);
    assert_eq!(modified, vec!["DFIntTaskSchedulerTargetFps".to_string()]);
    assert_eq!(after_map.get("FFlagOnlyBefore"), Some(&json!("False")));
}

#[test]
fn t1_f13_04_preset_and_format_mutations_preserve_custom_flags() {
    let _sandbox = QolTestSandbox::with_prefix("t1_f13_04");
    let snapshot = r#"{"DFIntTaskSchedulerTargetFps": 120, "FFlagMyCustom": "True"}"#;

    let step1 = FastFlagManager::update_preset_in_json(snapshot, &PresetUpdate::Fps(240))
        .expect("update FPS preset");
    let step2 = apply_preset_to_json(&step1, PRESET_GRAY_SKYBOX).expect("apply skybox preset");
    let formatted = FastFlagManager::format_json(&step2).expect("format json");

    let map: serde_json::Map<String, Value> = serde_json::from_str(&formatted).unwrap();
    assert_eq!(map["DFIntTaskSchedulerTargetFps"], json!(240));
    assert_eq!(map["FFlagMyCustom"], json!("True"));
    assert!(is_preset_applied_to_json(&formatted, PRESET_GRAY_SKYBOX));

    let restored: serde_json::Map<String, Value> = serde_json::from_str(snapshot).unwrap();
    assert_eq!(restored["DFIntTaskSchedulerTargetFps"], json!(120));
    assert!(restored.get("FFlagDebugSkyGray").is_none());
}

#[test]
fn t1_f13_05_save_from_json_persists_to_fake_version_and_syncs_config() {
    let sandbox = QolTestSandbox::with_prefix("t1_f13_05");
    let _harness = sandbox.enter_in_process_harness();
    let ver_dir = sandbox.create_fake_player_version("version-f13-001");

    let mut cfg = AppConfig::default();
    let valid_json = r#"{"DFIntTaskSchedulerTargetFps": 165, "FFlagDebugGraphicsPreferVulkan": "True"}"#;
    let (saved_cnt, path) =
        FastFlagManager::save_from_json(valid_json, &mut cfg, Some(&ver_dir)).expect("save_from_json");
    assert_eq!(saved_cnt, 2);
    assert!(path.is_file());
    assert_eq!(cfg.target_fps, 165);
    assert_eq!(cfg.rendering_api, RenderingApi::Vulkan);

    let err = FastFlagManager::save_from_json("{ invalid json !!!", &mut cfg, Some(&ver_dir));
    assert!(err.is_err());
    let disk_after = read_json_file(&path).unwrap();
    assert_eq!(disk_after["DFIntTaskSchedulerTargetFps"], json!(165));

    let mut history = FastFlagUndoHistory::new("{}".to_string());
    assert!(!history.can_undo());
    assert!(!history.can_redo());
    assert!(history.record(r#"{"DFIntTaskSchedulerTargetFps": 144}"#));
    assert!(history.record(r#"{"DFIntTaskSchedulerTargetFps": 240}"#));
    assert!(history.can_undo());
    assert_eq!(
        history.undo(),
        Some(r#"{"DFIntTaskSchedulerTargetFps": 144}"#)
    );
    assert!(history.can_redo());
    assert_eq!(history.undo(), Some("{}"));
    assert!(!history.can_undo());
    assert_eq!(
        history.redo(),
        Some(r#"{"DFIntTaskSchedulerTargetFps": 144}"#)
    );

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let tall = egui::vec2(1280.0, 4800.0);
    let _ = run_window_frame_with_size(
        &ctx,
        &mut win,
        vec![egui::Event::Key {
            key: egui::Key::Num2,
            physical_key: Some(egui::Key::Num2),
            pressed: true,
            repeat: false,
            modifiers: ctrl_modifiers(),
        }],
        ctrl_modifiers(),
        tall,
    );
    let ff_tab = run_window_frame_with_size(&ctx, &mut win, Vec::new(), egui::Modifiers::NONE, tall);
    let ed_pos = find_text_center(&ff_tab, "FastFlags Editor & Sync").expect("FastFlags Editor & Sync sub-tab");
    let ff_out = click_pos_tall(&ctx, &mut win, ed_pos);
    let ff_txt = extract_egui_texts(&ff_out);
    assert!(
        ff_txt.contains("Undo (Ctrl+Z)") && ff_txt.contains("Redo (Ctrl+Y)"),
        "FastFlags Editor & Sync sub-tab must render Undo/Redo buttons:\n{}",
        ff_txt
    );

    let drop_flags = sandbox.root().join("drop_flags.json");
    fs::write(&drop_flags, r#"{"FFlagDebugSkyGray": "True"}"#).expect("write drop_flags.json");
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 2600.0),
            )),
            dropped_files: vec![egui::DroppedFile {
                path: Some(drop_flags),
                ..Default::default()
            }],
            ..Default::default()
        },
        |c| win.update_ui(c),
    );
    let _ = run_window_frame_with_size(
        &ctx,
        &mut win,
        Vec::new(),
        egui::Modifiers::NONE,
        egui::vec2(1280.0, 2600.0),
    );
    let modal_out = run_window_frame_with_size(
        &ctx,
        &mut win,
        Vec::new(),
        egui::Modifiers::NONE,
        egui::vec2(1280.0, 2600.0),
    );
    let modal_txt = extract_egui_texts(&modal_out);
    assert!(
        modal_txt.contains("FastFlags Import Diff Preview"),
        "Dropping .json on FastFlags tab must open FastFlags Import Diff Preview modal:\n{}",
        modal_txt
    );
}

// ============================================================================
// F14: Bidirectional Studio <-> Player FastFlag Sync & Diff — 5 tests
// ============================================================================

#[test]
fn t1_f14_01_studio_profile_isolated_from_player_flags() {
    let sandbox = QolTestSandbox::with_prefix("t1_f14_01");
    let _env = sandbox.enter_in_process_env();
    let player_dir = sandbox.create_fake_player_version("version-f14-player");
    let studio_dir = sandbox.roblox_studio_dir();

    let mut cfg = AppConfig::default();
    FastFlagManager::save_from_json(
        r#"{"DFIntTaskSchedulerTargetFps": 360, "FFlagPlayerOnly": "True"}"#,
        &mut cfg,
        Some(&player_dir),
    )
    .expect("save Player flags");
    FastFlagManager::save_studio_from_json(
        r#"{"DFIntTaskSchedulerTargetFps": 120, "FFlagStudioOnly": "True"}"#,
        &mut cfg,
        Some(&studio_dir),
    )
    .expect("save Studio flags");

    let player_disk =
        read_json_file(&player_dir.join("ClientSettings").join("ClientAppSettings.json")).unwrap();
    let studio_disk =
        read_json_file(&studio_dir.join("ClientSettings").join("ClientAppSettings.json")).unwrap();

    assert_eq!(player_disk["DFIntTaskSchedulerTargetFps"], json!(360));
    assert_eq!(player_disk.get("FFlagPlayerOnly"), Some(&json!("True")));
    assert!(player_disk.get("FFlagStudioOnly").is_none());

    assert_eq!(studio_disk["DFIntTaskSchedulerTargetFps"], json!(120));
    assert_eq!(studio_disk.get("FFlagStudioOnly"), Some(&json!("True")));
    assert!(studio_disk.get("FFlagPlayerOnly").is_none());
}

#[test]
fn t1_f14_02_sanitize_studio_flags_strips_incompatible_player_flags() {
    let _sandbox = QolTestSandbox::with_prefix("t1_f14_02");
    let mut map = serde_json::Map::new();
    map.insert("FFlagDebugGraphicsDisableDirect3D11".to_string(), json!("True"));
    map.insert("FFlagHandleAltEnterFullscreenManually".to_string(), json!("True"));
    map.insert("FFlagDebugGraphicsPreferD3D11".to_string(), json!("True"));
    map.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(144));

    FastFlagManager::sanitize_studio_flags_map(&mut map);
    assert!(map.get("FFlagDebugGraphicsDisableDirect3D11").is_none());
    assert!(map.get("FFlagHandleAltEnterFullscreenManually").is_none());
    assert_eq!(map.get("FFlagDebugGraphicsPreferD3D11"), Some(&json!("True")));
    assert_eq!(map.get("DFIntTaskSchedulerTargetFps"), Some(&json!(144)));
}

#[test]
fn t1_f14_03_studio_flags_file_comment_stripping_and_reload() {
    let sandbox = QolTestSandbox::with_prefix("t1_f14_03");
    let _env = sandbox.enter_in_process_env();

    let studio_path = Paths::studio_flags_file();
    write_studio_flags_json(
        &studio_path,
        &json!({
            "DFIntTaskSchedulerTargetFps": 144,
            "FFlagDebugSkyGray": "True"
        }),
    )
    .expect("write studio_flags.json");

    let stripped = read_studio_flags_stripped(&studio_path).expect("strip comments");
    assert_eq!(stripped["DFIntTaskSchedulerTargetFps"], json!(144));

    let mut cfg = AppConfig::default();
    FastFlagManager::save_studio_from_json(
        &serde_json::to_string(&stripped).unwrap(),
        &mut cfg,
        Some(&sandbox.roblox_studio_dir()),
    )
    .expect("save studio flags");

    let (live_json, _) =
        FastFlagManager::get_live_studio_flags_json(&cfg, Some(&sandbox.roblox_studio_dir()));
    let live_map: Value = serde_json::from_str(&live_json).unwrap();
    assert_eq!(live_map["DFIntTaskSchedulerTargetFps"], json!(144));
    assert_eq!(live_map["FFlagDebugSkyGray"], json!("True"));
}

#[test]
fn t1_f14_04_player_to_studio_sync_excludes_incompatible_keys() {
    let sandbox = QolTestSandbox::with_prefix("t1_f14_04");
    let _harness = sandbox.enter_in_process_harness();
    let studio_dir = sandbox.roblox_studio_dir();

    let mut cfg = AppConfig::default();
    cfg.rendering_api = RenderingApi::Vulkan;
    cfg.target_fps = 144;

    let player_map = FastFlagManager::generate_flags(&cfg);
    let mut synced = serde_json::Map::new();
    for (k, v) in player_map {
        synced.insert(k, v);
    }
    FastFlagManager::sanitize_studio_flags_map(&mut synced);

    let json_text = serde_json::to_string(&synced).unwrap();
    FastFlagManager::save_studio_from_json(&json_text, &mut cfg, Some(&studio_dir))
        .expect("save synced Studio flags");

    let studio_disk =
        read_json_file(&studio_dir.join("ClientSettings").join("ClientAppSettings.json")).unwrap();
    assert!(studio_disk.get("FFlagHandleAltEnterFullscreenManually").is_none());
    assert!(studio_disk.get("FFlagDebugGraphicsDisableDirect3D11").is_none());
    assert_eq!(studio_disk["DFIntTaskSchedulerTargetFps"], json!(144));
    assert_eq!(studio_disk["FFlagDebugGraphicsPreferVulkan"], json!("True"));

    let mut diff_player = serde_json::Map::new();
    diff_player.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(144));
    diff_player.insert("FFlagDebugGraphicsPreferVulkan".to_string(), json!("True"));
    diff_player.insert(
        "FFlagHandleAltEnterFullscreenManually".to_string(),
        json!("True"),
    );
    diff_player.insert(
        "FFlagDebugGraphicsDisableDirect3D11".to_string(),
        json!("True"),
    );
    let mut diff_studio = serde_json::Map::new();

    let diff = FastFlagManager::compute_player_studio_diff(&diff_player, &diff_studio, None);
    assert_eq!(diff.only_player_count, 4);
    assert!(diff.excluded_for_studio_count >= 2);
    let alt_enter_entry = diff
        .entries
        .iter()
        .find(|e| e.key == "FFlagHandleAltEnterFullscreenManually")
        .expect("diff entry for FFlagHandleAltEnterFullscreenManually");
    assert!(alt_enter_entry.incompatible_for_studio.is_some());
    assert!(!alt_enter_entry.can_copy_to_studio());

    let res = FastFlagManager::sync_player_to_studio_map(&diff_player, &mut diff_studio, None);
    assert!(res
        .copied_keys
        .contains(&"DFIntTaskSchedulerTargetFps".to_string()));
    assert!(res
        .copied_keys
        .contains(&"FFlagDebugGraphicsPreferVulkan".to_string()));
    assert!(res
        .skipped_incompatible
        .iter()
        .any(|(k, _)| k == "FFlagHandleAltEnterFullscreenManually"));
    assert!(res
        .skipped_incompatible
        .iter()
        .any(|(k, _)| k == "FFlagDebugGraphicsDisableDirect3D11"));
    assert!(diff_studio.get("FFlagHandleAltEnterFullscreenManually").is_none());
    assert!(diff_studio.get("FFlagDebugGraphicsDisableDirect3D11").is_none());

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let ff_out = send_key_frame_tall(&ctx, &mut win, egui::Key::Num2, ctrl_modifiers());
    assert!(
        extract_egui_texts(&ff_out).contains("Studio <-> Player Sync & Diff"),
        "FastFlags tab must render Studio <-> Player Sync & Diff UI"
    );
}

#[test]
fn t1_f14_05_studio_to_player_sync_preserves_player_integrity() {
    let sandbox = QolTestSandbox::with_prefix("t1_f14_05");
    let _env = sandbox.enter_in_process_env();
    let player_dir = sandbox.create_fake_player_version("version-f14-p2");

    let player_base = r#"{"FFlagPlayerExclusive": "True", "DFIntTaskSchedulerTargetFps": 240}"#;
    let studio_source = r#"{"FFlagDebugSkyGray": "True"}"#;

    let (merged, count) =
        FastFlagManager::append_flags_from_json(player_base, studio_source).expect("merge studio->player");
    assert_eq!(count, 1);

    let mut cfg = AppConfig::default();
    FastFlagManager::save_from_json(&merged, &mut cfg, Some(&player_dir))
        .expect("save merged Player flags");

    let player_disk =
        read_json_file(&player_dir.join("ClientSettings").join("ClientAppSettings.json")).unwrap();
    assert_eq!(player_disk["FFlagPlayerExclusive"], json!("True"));
    assert_eq!(player_disk["FFlagDebugSkyGray"], json!("True"));
    assert_eq!(player_disk["DFIntTaskSchedulerTargetFps"], json!(240));

    let mut player_map = serde_json::Map::new();
    player_map.insert("FFlagPlayerExclusive".to_string(), json!("True"));
    player_map.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(240));

    let mut studio_map = serde_json::Map::new();
    studio_map.insert("FFlagDebugSkyGray".to_string(), json!("True"));
    studio_map.insert("FFlagStudioRibbonBarV2".to_string(), json!("True"));
    studio_map.insert("FFlagDebugGraphicsPreferOpenGL".to_string(), json!("True"));

    let diff = FastFlagManager::compute_player_studio_diff(&player_map, &studio_map, None);
    assert!(diff.excluded_for_player_count >= 2);

    let res = FastFlagManager::sync_studio_to_player_map(&studio_map, &mut player_map, None, None);
    assert_eq!(res.copied_keys, vec!["FFlagDebugSkyGray".to_string()]);
    assert!(res
        .skipped_incompatible
        .iter()
        .any(|(k, _)| k == "FFlagStudioRibbonBarV2"));
    assert!(res
        .skipped_incompatible
        .iter()
        .any(|(k, _)| k == "FFlagDebugGraphicsPreferOpenGL"));
    assert_eq!(player_map["FFlagPlayerExclusive"], json!("True"));
    assert_eq!(player_map["DFIntTaskSchedulerTargetFps"], json!(240));
    assert!(player_map.get("FFlagStudioRibbonBarV2").is_none());
}

// ============================================================================
// F15: Live Death Sound Preview ("Play Test Audio") — 5 tests
// ============================================================================

#[test]
fn t1_f15_01_embedded_sound_assets_valid_ogg_and_distinct() {
    let _sandbox = QolTestSandbox::with_prefix("t1_f15_01");
    let puff = AssetModManager::SOUND_DEFAULT_PUFF;
    let oof = AssetModManager::SOUND_CLASSIC_OOF;
    let mc = AssetModManager::SOUND_MINECRAFT_HURT;

    for asset in [puff, oof, mc] {
        assert!(asset.len() >= 1024);
        assert!(asset.starts_with(b"OggS"));
    }
    assert_ne!(puff, oof);
    assert_ne!(oof, mc);
    assert_ne!(puff, mc);
}

#[test]
fn t1_f15_02_classic_oof_applies_and_restores_default_with_backup() {
    let sandbox = QolTestSandbox::with_prefix("t1_f15_02");
    let ver_dir = sandbox.create_fake_player_version("version-f15-001");
    let sounds_dir = ver_dir.join("content").join("sounds");
    let ouch_path = sounds_dir.join("ouch.ogg");
    let vanilla = valid_test_ogg_bytes();
    fs::write(&ouch_path, &vanilla).unwrap();

    let mut cfg = AppConfig::default();
    cfg.sound_theme = SoundTheme::ClassicOof;
    AssetModManager::apply_sound_theme(&ver_dir, &cfg).expect("apply ClassicOof");
    assert_eq!(fs::read(&ouch_path).unwrap(), AssetModManager::SOUND_CLASSIC_OOF);
    assert!(sounds_dir.join(".vanilla_backup").join("ouch.ogg").is_file());

    cfg.sound_theme = SoundTheme::Default;
    AssetModManager::apply_sound_theme(&ver_dir, &cfg).expect("restore Default");
    assert_eq!(fs::read(&ouch_path).unwrap(), vanilla);
    assert!(!sounds_dir.join(".vanilla_backup").exists());
}

#[test]
fn t1_f15_03_minecraft_sound_theme_deploys_to_ouch_and_oof() {
    let sandbox = QolTestSandbox::with_prefix("t1_f15_03");
    let ver_dir = sandbox.create_fake_player_version("version-f15-002");

    let mut cfg = AppConfig::default();
    cfg.sound_theme = SoundTheme::Minecraft;
    AssetModManager::apply_sound_theme(&ver_dir, &cfg).expect("apply Minecraft");

    assert_eq!(
        fs::read(ver_dir.join("content").join("sounds").join("ouch.ogg")).unwrap(),
        AssetModManager::SOUND_MINECRAFT_HURT
    );
    assert_eq!(
        fs::read(ver_dir.join("content").join("sounds").join("oof.ogg")).unwrap(),
        AssetModManager::SOUND_MINECRAFT_HURT
    );
}

#[test]
fn t1_f15_04_custom_ogg_sound_theme_persists_config_and_deploys() {
    let sandbox = QolTestSandbox::with_prefix("t1_f15_04");
    let _env = sandbox.enter_in_process_env();
    let ver_dir = sandbox.create_fake_player_version("version-f15-003");

    let custom_ogg = valid_test_ogg_bytes();
    let custom_path = sandbox.root().join("custom_death.ogg");
    fs::write(&custom_path, &custom_ogg).unwrap();

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[
            ("sound_theme", json!("Custom")),
            ("custom_sound_path", json!(custom_path.to_string_lossy().to_string())),
        ],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let loaded = AppConfig::load();
    AssetModManager::apply_sound_theme(&ver_dir, &loaded).expect("apply custom ogg");
    assert_eq!(
        fs::read(ver_dir.join("content").join("sounds").join("ouch.ogg")).unwrap(),
        custom_ogg
    );
}

#[test]
fn t1_f15_05_corrupt_placeholder_detected_and_cleaned() {
    let sandbox = QolTestSandbox::with_prefix("t1_f15_05");
    let _harness = sandbox.enter_in_process_harness();

    let sounds_mod = sandbox.mods_content_dir().join("sounds");
    let small_ouch = sounds_mod.join("ouch.ogg");
    let placeholder_oof = sounds_mod.join("oof.ogg");
    let valid_custom = sandbox.root().join("valid.ogg");

    fs::write(&small_ouch, b"tiny_bad_ogg").unwrap();
    let mut ph_bytes = b"OggS Placeholder dummy audio".to_vec();
    ph_bytes.resize(1500, 0);
    fs::write(&placeholder_oof, &ph_bytes).unwrap();
    fs::write(&valid_custom, valid_test_ogg_bytes()).unwrap();

    assert!(AssetModManager::is_corrupt_placeholder(&small_ouch));
    assert!(AssetModManager::is_corrupt_placeholder(&placeholder_oof));
    assert!(!AssetModManager::is_corrupt_placeholder(&valid_custom));

    AssetModManager::clean_corrupt_placeholders();
    assert!(!small_ouch.exists());
    assert!(!placeholder_oof.exists());

    let bad_custom = sandbox.root().join("bad_custom.ogg");
    fs::write(&bad_custom, b"OggS Placeholder").unwrap();
    let mut cfg = AppConfig::default();
    cfg.sound_theme = SoundTheme::Custom;
    cfg.custom_sound_path = Some(bad_custom.to_string_lossy().to_string());
    assert!(
        resolve_sound_preview_source(&cfg).is_err(),
        "resolve_sound_preview_source must reject corrupt placeholder custom sound"
    );

    cfg.sound_theme = SoundTheme::ClassicOof;
    cfg.custom_sound_path = None;
    let src = resolve_sound_preview_source(&cfg).expect("resolve ClassicOof preview source");
    let (bytes, info) = load_and_validate_audio_bytes(&src).expect("decode ClassicOof audio");
    assert!(!bytes.is_empty());
    assert!(info.channels >= 1);
    assert!(info.sample_rate > 0);

    let player = AudioPreviewPlayer::default();
    assert!(!player.is_playing());

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let mods_tab = send_key_frame_tall(&ctx, &mut win, egui::Key::Num4, ctrl_modifiers());
    let fs_pos = find_text_center(&mods_tab, "Fonts & Sounds").expect("Fonts & Sounds sub-tab");
    let mods_out = click_pos_tall(&ctx, &mut win, fs_pos);
    let rendered = extract_egui_texts(&mods_out);
    assert!(
        rendered.contains("Play Test Audio"),
        "Mods & Assets -> Fonts & Sounds (Ctrl+4) must expose 'Play Test Audio' button:\n{}",
        rendered
    );
}

// ============================================================================
// F16: Mod Pack Priority Ordering & Conflict Winner Indicator — 5 tests
// ============================================================================

#[test]
fn t1_f16_01_config_mod_pack_order_roundtrips_through_app_config() {
    let sandbox = QolTestSandbox::with_prefix("t1_f16_01");
    let _env = sandbox.enter_in_process_env();

    let defaults = default_config_json();
    assert!(
        defaults.get("mod_pack_order").is_some(),
        "AppConfig default JSON must define 'mod_pack_order'"
    );

    let mut cfg_val = defaults;
    merge_json_fields(
        &mut cfg_val,
        &[("mod_pack_order", json!(["ZetaPack", "AlphaPack"]))],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let loaded = AppConfig::load();
    let out = serde_json::to_value(&loaded).unwrap();
    assert_eq!(out["mod_pack_order"], json!(["ZetaPack", "AlphaPack"]));
}

#[test]
fn t1_f16_02_scan_mod_packs_detects_overlapping_asset_conflicts() {
    let sandbox = QolTestSandbox::with_prefix("t1_f16_02");
    create_mod_pack(
        &sandbox.mod_packs_dir(),
        "PackAlpha",
        &[("textures/sky_up.png", b"ALPHA_SKY"), ("textures/alpha_only.png", b"A")],
    );
    create_mod_pack(
        &sandbox.mod_packs_dir(),
        "PackBeta",
        &[("textures/sky_up.png", b"BETA_SKY"), ("textures/beta_only.png", b"B")],
    );

    let (packs, conflicts) =
        AssetModManager::scan_mod_packs_in(&sandbox.mod_packs_dir(), &AppConfig::default());
    assert_eq!(packs.len(), 2);
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].rel_path, "textures/sky_up.png");
    assert_eq!(conflicts[0].packs.len(), 2);
}

#[test]
fn t1_f16_03_disabling_conflicting_pack_resolves_conflict() {
    let sandbox = QolTestSandbox::with_prefix("t1_f16_03");
    create_mod_pack(
        &sandbox.mod_packs_dir(),
        "PackAlpha",
        &[("textures/sky_up.png", b"ALPHA_SKY")],
    );
    create_mod_pack(
        &sandbox.mod_packs_dir(),
        "PackBeta",
        &[("textures/sky_up.png", b"BETA_SKY")],
    );

    let mut cfg = AppConfig::default();
    cfg.disabled_mod_packs.push("PackBeta".to_string());
    let (packs, conflicts) = AssetModManager::scan_mod_packs_in(&sandbox.mod_packs_dir(), &cfg);

    assert!(conflicts.is_empty());
    assert!(packs.iter().find(|p| p.name == "PackAlpha").unwrap().enabled);
    assert!(!packs.iter().find(|p| p.name == "PackBeta").unwrap().enabled);
}

#[test]
fn t1_f16_04_apply_mods_deploys_enabled_packs_and_skips_disabled() {
    let sandbox = QolTestSandbox::with_prefix("t1_f16_04");
    let _env = sandbox.enter_in_process_env();
    let ver_dir = sandbox.create_fake_player_version("version-f16-001");

    create_mod_pack(
        &sandbox.mod_packs_dir(),
        "PackAlpha",
        &[("textures/alpha_only.png", b"ALPHA_BYTES")],
    );
    create_mod_pack(
        &sandbox.mod_packs_dir(),
        "PackBeta",
        &[("textures/beta_only.png", b"BETA_BYTES")],
    );

    let mut cfg = AppConfig::default();
    cfg.disabled_mod_packs.push("PackBeta".to_string());
    AssetModManager::apply_mods(&ver_dir, &cfg).expect("apply_mods");

    assert_eq!(
        fs::read(ver_dir.join("content").join("textures").join("alpha_only.png")).unwrap(),
        b"ALPHA_BYTES"
    );
    assert!(!ver_dir.join("content").join("textures").join("beta_only.png").exists());
}

#[test]
fn t1_f16_05_mod_pack_priority_reordering_updates_active_order() {
    let sandbox = QolTestSandbox::with_prefix("t1_f16_05");
    let _env = sandbox.enter_in_process_env();
    let ver_dir = sandbox.create_fake_player_version("version-f16-002");

    let bytes_first = b"PNG_CROSSHAIR_FIRST";
    let bytes_second = b"PNG_CROSSHAIR_SECOND";
    create_mod_pack(
        &sandbox.mod_packs_dir(),
        "First",
        &[("textures/crosshair.png", bytes_first)],
    );
    create_mod_pack(
        &sandbox.mod_packs_dir(),
        "Second",
        &[("textures/crosshair.png", bytes_second)],
    );

    // Order 1: ["First", "Second"]
    let mut cfg1_val = default_config_json();
    merge_json_fields(&mut cfg1_val, &[("mod_pack_order", json!(["First", "Second"]))]);
    write_json_file(&Paths::config_file(), &cfg1_val).unwrap();
    let cfg1 = AppConfig::load();
    AssetModManager::apply_mods(&ver_dir, &cfg1).expect("apply mods order 1");
    let deployed_1 = fs::read(ver_dir.join("content").join("textures").join("crosshair.png")).unwrap();

    // Order 2 (swapped): ["Second", "First"]
    let mut cfg2_val = default_config_json();
    merge_json_fields(&mut cfg2_val, &[("mod_pack_order", json!(["Second", "First"]))]);
    write_json_file(&Paths::config_file(), &cfg2_val).unwrap();
    let cfg2 = AppConfig::load();
    AssetModManager::apply_mods(&ver_dir, &cfg2).expect("apply mods order 2");
    let deployed_2 = fs::read(ver_dir.join("content").join("textures").join("crosshair.png")).unwrap();

    assert_ne!(
        deployed_1, deployed_2,
        "Swapping mod_pack_order between ['First', 'Second'] and ['Second', 'First'] must flip the winning crosshair.png asset"
    );
}

// ============================================================================
// F17: 1-Click `.zip` Mod Pack Importer & Drag-and-Drop — 5 tests
// ============================================================================

#[test]
fn t1_f17_01_create_mod_pack_sanitizes_name_and_provisions_layout() {
    let sandbox = QolTestSandbox::with_prefix("t1_f17_01");
    let _env = sandbox.enter_in_process_env();

    let pack_dir = AssetModManager::create_mod_pack("My Dark Sky!").expect("create mod pack");
    assert_eq!(pack_dir, sandbox.mod_packs_dir().join("My_Dark_Sky"));
    assert!(pack_dir.join("content").join("textures").is_dir());
}

#[test]
fn t1_f17_02_zip_mod_pack_fixture_extracts_content_tree_safely() {
    let sandbox = QolTestSandbox::with_prefix("t1_f17_02");
    let _harness = sandbox.enter_in_process_harness();

    let png_path = sandbox.root().join("sky.png");
    create_test_png(&png_path, 16, 16).unwrap();
    let png_bytes = fs::read(&png_path).unwrap();
    let ogg_bytes = valid_test_ogg_bytes();

    let zip_path = sandbox.root().join("ZipPack.zip");
    create_zip_fixture(
        &zip_path,
        &[
            ("content/textures/sky.png", &png_bytes),
            ("content/sounds/ouch.ogg", &ogg_bytes),
        ],
    )
    .expect("create ZipPack.zip");

    let info = AssetModManager::import_mod_pack_from_zip_in(&sandbox.mod_packs_dir(), &zip_path)
        .expect("import ZipPack.zip into mod packs dir");
    assert_eq!(info.name, "ZipPack");
    assert_eq!(info.file_count, 2);
    assert!(sandbox
        .mod_packs_dir()
        .join("ZipPack")
        .join("content")
        .join("textures")
        .join("sky.png")
        .is_file());
    assert!(sandbox
        .mod_packs_dir()
        .join("ZipPack")
        .join("content")
        .join("sounds")
        .join("ouch.ogg")
        .is_file());

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let out = send_key_frame(&ctx, &mut win, egui::Key::Num4, ctrl_modifiers());
    let rendered_lower = extract_egui_texts(&out).to_ascii_lowercase();
    assert!(
        rendered_lower.contains(".zip")
            || (rendered_lower.contains("import") && rendered_lower.contains("zip")),
        "Mods tab (Ctrl+4) must render .zip mod pack import UI (M4), got:\n{}",
        rendered_lower
    );
}

#[test]
fn t1_f17_03_zip_single_top_wrapper_flattens_into_pack_dir() {
    let sandbox = QolTestSandbox::with_prefix("t1_f17_03");
    let png_path = sandbox.root().join("ui.png");
    create_test_png(&png_path, 16, 16).unwrap();
    let png_bytes = fs::read(&png_path).unwrap();

    let zip_path = sandbox.root().join("WrappedPack.zip");
    create_zip_fixture(&zip_path, &[("WrappedPack/content/textures/ui.png", &png_bytes)])
        .expect("create WrappedPack.zip");

    let info = AssetModManager::import_mod_pack_from_zip_in(&sandbox.mod_packs_dir(), &zip_path)
        .expect("import WrappedPack.zip with top-level wrapper flattening");
    assert_eq!(info.name, "WrappedPack");
    assert_eq!(info.rel_paths, vec!["textures/ui.png".to_string()]);
    assert!(sandbox
        .mod_packs_dir()
        .join("WrappedPack")
        .join("content")
        .join("textures")
        .join("ui.png")
        .is_file());

    let (packs, _) =
        AssetModManager::scan_mod_packs_in(&sandbox.mod_packs_dir(), &AppConfig::default());
    assert_eq!(packs.len(), 1);
    assert_eq!(packs[0].rel_paths, vec!["textures/ui.png".to_string()]);
}

#[test]
fn t1_f17_04_zip_slip_mod_pack_flagged_and_blocked() {
    let sandbox = QolTestSandbox::with_prefix("t1_f17_04");
    let evil_zip = sandbox.root().join("evil_pack.zip");
    create_zip_slip_fixture(
        &evil_zip,
        &[
            ("../escape.txt", b"bad1"),
            ("..\\escape_win.txt", b"bad2"),
            ("/abs.txt", b"bad3"),
            ("C:\\bad.txt", b"bad4"),
        ],
        &[("content/textures/ok.png", b"PNG_OK")],
    )
    .expect("create evil zip");

    let err = AssetModManager::import_mod_pack_from_zip_in(&sandbox.mod_packs_dir(), &evil_zip)
        .expect_err("Zip-Slip mod pack must be rejected by AssetModManager");
    assert!(!err.is_empty());

    let (packs, _) =
        AssetModManager::scan_mod_packs_in(&sandbox.mod_packs_dir(), &AppConfig::default());
    assert!(packs.is_empty());
    assert!(!sandbox.mod_packs_dir().join("evil_pack").exists());
    for forbidden in ["escape.txt", "escape_win.txt", "abs.txt", "bad.txt"] {
        assert!(!sandbox.root().join(forbidden).exists());
        assert!(!sandbox.mod_packs_dir().join(forbidden).exists());
        assert!(!sandbox.mods_dir().join(forbidden).exists());
    }
}

#[test]
fn t1_f17_05_imported_pack_deploys_to_fake_version_and_strips_in_safe_mode() {
    let sandbox = QolTestSandbox::with_prefix("t1_f17_05");
    let _harness = sandbox.enter_in_process_harness();
    let ver_dir = sandbox.create_fake_player_version("version-f17-001");

    create_mod_pack(
        &sandbox.mod_packs_dir(),
        "ImportedHud",
        &[("textures/custom_hud.png", b"HUD_PNG_BYTES")],
    );
    let cfg = AppConfig::default();
    AssetModManager::apply_mods(&ver_dir, &cfg).expect("apply imported pack");

    assert!(ver_dir.join("content").join("textures").join("custom_hud.png").is_file());
    assert!(ver_dir.join(".oxidestrap_mod_manifest.json").is_file());
    assert!(sandbox
        .mod_packs_dir()
        .join("ImportedHud")
        .join("content")
        .join("textures")
        .join("custom_hud.png")
        .is_file());

    AssetModManager::strip_mods_for_safe_mode(&ver_dir).expect("strip mods in safe mode");
    assert!(!ver_dir.join("content").join("textures").join("custom_hud.png").exists());
    assert!(!ver_dir.join(".oxidestrap_mod_manifest.json").exists());
    assert!(sandbox
        .mod_packs_dir()
        .join("ImportedHud")
        .join("content")
        .join("textures")
        .join("custom_hud.png")
        .is_file());

    let drop_zip = sandbox.root().join("DropZip.zip");
    create_zip_fixture(
        &drop_zip,
        &[("DropZip/content/textures/zip_drop.png", b"PNG_ZIP_DROP")],
    )
    .expect("create DropZip.zip");

    let drop_dir = sandbox.root().join("DropFolder");
    fs::create_dir_all(drop_dir.join("textures")).unwrap();
    fs::write(drop_dir.join("textures").join("dir_drop.png"), b"PNG_DIR_DROP").unwrap();

    let loose_drop = sandbox.root().join("loose_drop.png");
    fs::write(&loose_drop, b"PNG_LOOSE_DROP").unwrap();

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let _ = send_key_frame_tall(&ctx, &mut win, egui::Key::Num4, ctrl_modifiers());

    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 2600.0),
            )),
            dropped_files: vec![
                egui::DroppedFile {
                    path: Some(drop_zip),
                    ..Default::default()
                },
                egui::DroppedFile {
                    path: Some(drop_dir),
                    ..Default::default()
                },
                egui::DroppedFile {
                    path: Some(loose_drop),
                    ..Default::default()
                },
            ],
            ..Default::default()
        },
        |c| win.update_ui(c),
    );

    assert!(sandbox
        .mod_packs_dir()
        .join("DropZip")
        .join("content")
        .join("textures")
        .join("zip_drop.png")
        .is_file());
    assert!(sandbox
        .mod_packs_dir()
        .join("DropFolder")
        .join("content")
        .join("textures")
        .join("dir_drop.png")
        .is_file());
    assert!(sandbox
        .mod_packs_dir()
        .join("loose_drop")
        .join("content")
        .join("textures")
        .join("loose_drop.png")
        .is_file());
}

// ============================================================================
// F18: Automatic Cache & Log Maintenance + Selective Clean — 5 tests
// ============================================================================

#[test]
fn t1_f18_01_cleaner_config_fields_roundtrip_through_app_config() {
    let sandbox = QolTestSandbox::with_prefix("t1_f18_01");
    let _env = sandbox.enter_in_process_env();

    let defaults = default_config_json();
    for key in [
        "clean_logs",
        "clean_http_cache",
        "clean_crash_dumps",
        "log_retention_days",
        "auto_clean_on_launch",
        "auto_clean_on_exit",
    ] {
        assert!(
            defaults.get(key).is_some(),
            "AppConfig default JSON must define '{}'",
            key
        );
    }

    let mut cfg_val = defaults;
    merge_json_fields(
        &mut cfg_val,
        &[
            ("clean_logs", json!(false)),
            ("clean_http_cache", json!(true)),
            ("clean_crash_dumps", json!(false)),
            ("log_retention_days", json!(14)),
            ("auto_clean_on_launch", json!(true)),
            ("auto_clean_on_exit", json!(true)),
        ],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let loaded = AppConfig::load();
    let out = serde_json::to_value(&loaded).unwrap();
    assert_json_fields(
        &out,
        &[
            ("clean_logs", json!(false)),
            ("clean_http_cache", json!(true)),
            ("clean_crash_dumps", json!(false)),
            ("log_retention_days", json!(14)),
            ("auto_clean_on_launch", json!(true)),
            ("auto_clean_on_exit", json!(true)),
        ],
    );
}

#[test]
fn t1_f18_02_analyze_cache_counts_logs_http_and_crash_dumps() {
    let sandbox = QolTestSandbox::with_prefix("t1_f18_02");
    let _env = sandbox.enter_in_process_env();
    fs::create_dir_all(sandbox.roblox_dir().join("http")).unwrap();
    fs::create_dir_all(sandbox.roblox_dir().join("rbx-storage")).unwrap();

    fs::write(sandbox.roblox_dir().join("http").join("tex.bin"), vec![1u8; 512]).unwrap();
    fs::write(sandbox.roblox_dir().join("rbx-storage").join("blob.bin"), vec![2u8; 512]).unwrap();
    fs::write(sandbox.roblox_dir().join("crash_01.dmp"), vec![3u8; 256]).unwrap();
    fs::write(sandbox.roblox_dir().join("crash_02.mdmp"), vec![4u8; 256]).unwrap();

    let report = RobloxCleaner::analyze_cache(Some(&sandbox.roblox_dir()));
    assert_eq!(report.http_cache_count, 2);
    assert_eq!(report.crash_dump_count, 2);
    assert!(report.total_bytes >= 1536);
}

#[test]
fn t1_f18_03_clean_with_age_zero_purges_logs_and_preserves_protected_files() {
    let sandbox = QolTestSandbox::with_prefix("t1_f18_03");
    let _harness = sandbox.enter_in_process_harness();
    let log_file = sandbox.roblox_logs_dir().join("old_session.log");
    let settings = sandbox
        .roblox_dir()
        .join("ClientSettings")
        .join("ClientAppSettings.json");
    let app_xml = sandbox.roblox_dir().join("AppSettings.xml");
    let cookies = sandbox.roblox_dir().join("RobloxCookies.dat");

    fs::write(&log_file, b"stale log content").unwrap();
    fs::write(&settings, b"{}").unwrap();
    fs::write(&app_xml, b"<Settings/>").unwrap();
    fs::write(&cookies, b"cookie_data").unwrap();

    let res = RobloxCleaner::clean_with_age(Some(&sandbox.roblox_dir()), Duration::ZERO);
    assert!(res.files_deleted >= 1);
    assert!(!log_file.exists());
    assert!(settings.is_file());
    assert!(app_xml.is_file());
    assert!(cookies.is_file());

    // Selective category cleaning: HTTP cache only, preserving logs & crash dumps
    let http_dir = sandbox.roblox_dir().join("http");
    fs::create_dir_all(&http_dir).unwrap();
    let http_blob = http_dir.join("tex.bin");
    let keep_log = sandbox.roblox_logs_dir().join("keep.log");
    let keep_dmp = sandbox.roblox_dir().join("keep.dmp");
    fs::write(&http_blob, vec![0xAA; 256]).unwrap();
    fs::write(&keep_log, b"keep log").unwrap();
    fs::write(&keep_dmp, b"keep dump").unwrap();

    let mut selective_cfg = AppConfig::default();
    selective_cfg.clean_logs = false;
    selective_cfg.clean_http_cache = true;
    selective_cfg.clean_crash_dumps = false;
    selective_cfg.log_retention_days = 0;
    assert!(!CleanOptions::from_config(&selective_cfg).clean_logs);
    assert!(CleanOptions::from_config(&selective_cfg).clean_http_cache);

    let report = RobloxCleaner::analyze_cache_with_config(Some(&sandbox.roblox_dir()), &selective_cfg);
    assert_eq!(report.http_cache_count, 1);
    assert_eq!(report.stale_log_count, 0);
    assert_eq!(report.crash_dump_count, 0);

    let (clean_res, summary) =
        TrayCompanion::clean_cache_with_config_and_summary(Some(&sandbox.roblox_dir()), &selective_cfg);
    assert_eq!(clean_res.files_deleted, 1);
    assert!(summary.contains("Freed"));
    assert!(!http_blob.exists());
    assert!(keep_log.is_file());
    assert!(keep_dmp.is_file());

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let tab7 = send_key_frame_tall(&ctx, &mut win, egui::Key::Num7, ctrl_modifiers());
    let cache_pos = find_text_center(&tab7, "Cache & Storage").expect("Cache & Storage sub-tab");
    let out = click_pos_tall(&ctx, &mut win, cache_pos);
    let rendered = extract_egui_texts(&out);
    assert!(
        rendered.contains("HTTP / Texture Cache")
            && rendered.contains("Crash Dumps (.dmp/.mdmp)"),
        "Setup & Maintenance -> Cache & Storage must render selective cleaner checkboxes, got:\n{}",
        rendered
    );
}

#[test]
fn t1_f18_04_log_retention_age_preserves_fresh_logs_under_threshold() {
    let sandbox = QolTestSandbox::with_prefix("t1_f18_04");
    let _harness = sandbox.enter_in_process_harness();
    let fresh_log = sandbox.roblox_logs_dir().join("fresh_session.log");
    let http_file = sandbox.roblox_dir().join("http").join("tex.bin");
    fs::create_dir_all(http_file.parent().unwrap()).unwrap();
    fs::write(&fresh_log, b"fresh log content").unwrap();
    fs::write(&http_file, vec![0xAA; 1024]).unwrap();

    let seven_days = Duration::from_secs(7 * 86400);
    assert!(!RobloxCleaner::is_stale_log(&fresh_log, seven_days));

    let opts = CleanOptions {
        log_retention_days: 7,
        ..Default::default()
    };
    assert_eq!(opts.log_max_age(), seven_days);

    let res = RobloxCleaner::clean_with_age(Some(&sandbox.roblox_dir()), seven_days);
    assert!(res.files_deleted >= 1);
    assert!(fresh_log.is_file(), "Fresh log within retention window must survive");
    assert!(!http_file.exists(), "HTTP cache must still be cleaned");

    // Auto-clean on launch/exit contracts
    let mut auto_cfg = AppConfig::default();
    assert!(RobloxCleaner::run_auto_clean_on_launch(Some(&sandbox.roblox_dir()), &auto_cfg).is_none());
    assert!(RobloxCleaner::run_auto_clean_on_exit(Some(&sandbox.roblox_dir()), &auto_cfg).is_none());

    auto_cfg.auto_clean_on_launch = true;
    auto_cfg.auto_clean_on_exit = true;
    auto_cfg.log_retention_days = 7;
    assert!(RobloxCleaner::run_auto_clean_on_launch(None, &auto_cfg).is_none());

    fs::write(&http_file, vec![0xBB; 512]).unwrap();
    let launch_res = RobloxCleaner::run_auto_clean_on_launch(Some(&sandbox.roblox_dir()), &auto_cfg)
        .expect("Auto-clean on launch must execute on explicit sandbox dir");
    assert_eq!(launch_res.files_deleted, 1);
    assert!(fresh_log.is_file(), "Fresh log under 7d retention must survive auto-clean");

    fs::write(&http_file, vec![0xCC; 512]).unwrap();
    let exit_res = RobloxCleaner::run_auto_clean_on_exit(Some(&sandbox.roblox_dir()), &auto_cfg)
        .expect("Auto-clean on exit must execute on explicit sandbox dir");
    assert_eq!(exit_res.files_deleted, 1);
    assert!(fresh_log.is_file());

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let tab7 = send_key_frame_tall(&ctx, &mut win, egui::Key::Num7, ctrl_modifiers());
    let cache_pos = find_text_center(&tab7, "Cache & Storage").expect("Cache & Storage sub-tab");
    let out = click_pos_tall(&ctx, &mut win, cache_pos);
    let rendered = extract_egui_texts(&out);
    assert!(
        rendered.contains("Log Retention Age:")
            && rendered.contains("Auto-clean before Roblox launch")
            && rendered.contains("Auto-clean after Roblox exit"),
        "Setup & Maintenance -> Cache & Storage must render retention and auto-clean controls, got:\n{}",
        rendered
    );
}

#[test]
fn t1_f18_05_is_safe_to_delete_protects_binaries_configs_and_versions() {
    let sandbox = QolTestSandbox::with_prefix("t1_f18_05");
    assert!(!RobloxCleaner::is_safe_to_delete(Path::new("C:\\Roblox\\RobloxPlayerBeta.exe")));
    assert!(!RobloxCleaner::is_safe_to_delete(Path::new("C:\\Roblox\\RobloxStudioBeta.exe")));
    assert!(!RobloxCleaner::is_safe_to_delete(Path::new("C:\\Roblox\\ClientSettings\\ClientAppSettings.json")));
    assert!(!RobloxCleaner::is_safe_to_delete(Path::new("C:\\Roblox\\AppSettings.xml")));
    assert!(!RobloxCleaner::is_safe_to_delete(Path::new("C:\\Roblox\\GlobalBasicSettings_13.xml")));
    assert!(!RobloxCleaner::is_safe_to_delete(Path::new("C:\\Roblox\\RobloxCookies.dat")));
    assert!(!RobloxCleaner::is_safe_to_delete(&sandbox.roblox_versions_dir()));

    assert!(RobloxCleaner::is_safe_to_delete(&sandbox.roblox_logs_dir().join("session.log")));
    assert!(RobloxCleaner::is_safe_to_delete(&sandbox.roblox_dir().join("http").join("cache.tmp")));
    assert!(RobloxCleaner::is_safe_to_delete(&sandbox.roblox_dir().join("crash.dmp")));
}

// ============================================================================
// F19: Server History Full View, Ping Filter & Visit Stats — 5 tests
// ============================================================================

#[test]
fn t1_f19_01_server_history_retains_more_than_25_entries() {
    let sandbox = QolTestSandbox::with_prefix("t1_f19_01");
    let _env = sandbox.enter_in_process_env();

    for i in 0..30u32 {
        AppState::record_server_history_with_user(
            &format!("128.116.50.{}", 10 + i),
            "Ashburn, US",
            Some(20 + i),
            Some(1818),
            Some(format!("job-{:02}", i)),
            Some("TestUser".to_string()),
        );
    }

    let state = AppState::load_raw();
    assert_eq!(
        state.server_history.len(),
        30,
        "Server history cap must be lifted above 25 so all 30 entries persist"
    );
}

#[test]
fn t1_f19_02_rejoin_increments_visit_count_and_tracks_best_ping_ms() {
    let sandbox = QolTestSandbox::with_prefix("t1_f19_02");
    let _env = sandbox.enter_in_process_env();

    for ping in [68, 21, 44] {
        AppState::record_server_history_with_user(
            "128.116.63.1",
            "Los Angeles, US",
            Some(ping),
            Some(4483381587),
            Some("rejoin-job-uuid".to_string()),
            Some("Tester".to_string()),
        );
    }

    let state_json = read_json_file(&Paths::state_file()).expect("read state.json");
    let history = state_json["server_history"].as_array().expect("server_history array");
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].get("visit_count"), Some(&json!(3)));
    assert_eq!(history[0].get("best_ping_ms"), Some(&json!(21)));
    assert_eq!(history[0].get("ping_ms"), Some(&json!(44)));
}

#[test]
fn t1_f19_03_sort_and_filter_favorites_first_newest_lowest_ping() {
    let sandbox = QolTestSandbox::with_prefix("t1_f19_03");
    let _env = sandbox.enter_in_process_env();
    let mut entries = Vec::new();
    for i in 0..25u64 {
        entries.push(make_history_entry(
            Some(1818),
            Some(&format!("job-{:02}", i)),
            Some(&format!("Game {}", i)),
            None,
            &format!("128.116.1.{}", 10 + i),
            "Chicago, US",
            Some((100 - i * 3) as u32),
            1_700_000_000 + i,
        ));
    }

    let mut state = AppState::default();
    state.toggle_server_favorite(&entries[5]);

    let fav_sorted = sort_and_filter_server_history(
        &entries,
        &state,
        "",
        ServerHistorySort::FavoritesFirst,
        false,
    );
    assert_eq!(fav_sorted.len(), 25);
    assert_eq!(fav_sorted[0].job_id.as_deref(), Some("job-05"));

    let newest = sort_and_filter_server_history(&entries, &state, "", ServerHistorySort::Newest, false);
    assert_eq!(newest[0].job_id.as_deref(), Some("job-24"));

    let lowest_ping =
        sort_and_filter_server_history(&entries, &state, "", ServerHistorySort::LowestPing, false);
    assert_eq!(lowest_ping[0].ping_ms, Some(28));
}

#[test]
fn t1_f19_04_search_filter_matches_game_location_note_user_and_masks_ip() {
    let sandbox = QolTestSandbox::with_prefix("t1_f19_04");
    let _env = sandbox.enter_in_process_env();
    let e1 = make_history_entry(
        Some(1818),
        Some("job-alpha"),
        Some("Alpha Arena"),
        Some("Alice"),
        "128.116.77.88",
        "Tokyo, JP",
        Some(35),
        100,
    );
    let e2 = make_history_entry(
        Some(2929),
        Some("job-beta"),
        Some("Beta Obby"),
        Some("Bob"),
        "128.116.99.11",
        "London, UK",
        Some(55),
        200,
    );
    let entries = vec![e1.clone(), e2];

    let mut state = AppState::default();
    state.set_server_note(&e1, "Low latency hub");

    assert_eq!(
        sort_and_filter_server_history(&entries, &state, "latency", ServerHistorySort::Newest, true)
            .len(),
        1
    );
    assert_eq!(
        sort_and_filter_server_history(&entries, &state, "2929", ServerHistorySort::Newest, true)
            .len(),
        1
    );
    assert_eq!(
        sort_and_filter_server_history(&entries, &state, "alice", ServerHistorySort::Newest, true)
            .len(),
        1
    );
    assert_eq!(
        sort_and_filter_server_history(
            &entries,
            &state,
            "128.116.77.88",
            ServerHistorySort::Newest,
            false
        )
        .len(),
        1
    );
    assert_eq!(
        sort_and_filter_server_history(
            &entries,
            &state,
            "128.116.77.88",
            ServerHistorySort::Newest,
            true
        )
        .len(),
        0,
        "Raw IP search must not leak matches when hide_ip is true"
    );
}

#[test]
fn t1_f19_05_favorite_toggle_and_clear_unstarred_preserves_starred_and_notes() {
    let sandbox = QolTestSandbox::with_prefix("t1_f19_05");
    let _env = sandbox.enter_in_process_env();

    for i in 0..5u32 {
        AppState::record_server_history_with_user(
            &format!("128.116.10.{}", 10 + i),
            "Frankfurt, DE",
            Some(30 + i),
            Some(1818),
            Some(format!("job-keep-{}", i)),
            None,
        );
    }

    let mut state = AppState::load_raw();
    let fav_a = state.server_history[0].clone();
    let fav_b = state.server_history[2].clone();
    assert!(state.toggle_server_favorite(&fav_a));
    assert!(state.toggle_server_favorite(&fav_b));
    state.set_server_note(&fav_a, "Main Hub");
    state.set_server_note(&fav_b, "Backup Hub");

    let removed = state.clear_unstarred_server_history();
    assert_eq!(removed, 3);
    state.save().expect("save state");

    let reloaded = AppState::load_raw();
    assert_eq!(reloaded.server_history.len(), 2);
    assert_eq!(reloaded.get_server_note(&fav_a), Some("Main Hub"));
    assert_eq!(reloaded.get_server_note(&fav_b), Some("Backup Hub"));
}

// ============================================================================
// F20: Server History Export & Flexible Link Copy — 5 tests
// ============================================================================

#[test]
fn t1_f20_01_format_join_uri_with_and_without_job_id() {
    let _sandbox = QolTestSandbox::with_prefix("t1_f20_01");
    assert_eq!(
        TrayCompanion::format_join_uri(1818, Some("abc-123")),
        "roblox://experiences/start?placeId=1818&gameInstanceId=abc-123"
    );
    assert_eq!(
        TrayCompanion::format_join_uri(1818, None),
        "roblox://experiences/start?placeId=1818"
    );
}

#[test]
fn t1_f20_02_flexible_link_formats_web_url_and_place_job_pair() {
    let sandbox = QolTestSandbox::with_prefix("t1_f20_02");
    let _harness = sandbox.enter_in_process_harness();
    let entry = make_history_entry(
        Some(4483381587),
        Some("uuid-xyz"),
        Some("Demo Place"),
        None,
        "128.116.50.10",
        "Ashburn, US",
        Some(22),
        1000,
    );

    let pid = entry.place_id.unwrap();
    let jid = entry.job_id.as_deref().unwrap();
    let deep = TrayCompanion::format_join_uri(pid, Some(jid));
    let web = format_roblox_web_url(pid);
    let pair = format_place_job_pair(pid, Some(jid));
    assert_eq!(
        deep,
        "roblox://experiences/start?placeId=4483381587&gameInstanceId=uuid-xyz"
    );
    assert_eq!(web, "https://www.roblox.com/games/4483381587");
    assert_eq!(pair, "4483381587:uuid-xyz");
    assert_eq!(format_place_job_pair(pid, None), "4483381587");
    assert_eq!(
        LaunchParams::parse_quick_join_input(&pair, None).unwrap(),
        deep
    );

    let mut state = AppState::default();
    state.server_history = vec![entry];
    state.save().unwrap();

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let out = send_key_frame_tall(&ctx, &mut win, egui::Key::Num1, ctrl_modifiers());
    let rendered = extract_egui_texts(&out);
    assert!(
        rendered.contains("Copy Link")
            && rendered.contains("Copy Web URL")
            && rendered.contains("Copy placeId:jobId"),
        "Server history row must render all 3 link copy buttons, got:\n{}",
        rendered
    );
}

#[test]
fn t1_f20_03_server_history_json_export_roundtrip_all_and_favorites() {
    let sandbox = QolTestSandbox::with_prefix("t1_f20_03");
    let _env = sandbox.enter_in_process_env();
    let mut state = AppState::default();
    let fav = make_history_entry(
        Some(1818),
        Some("fav-job"),
        Some("Starred World"),
        Some("Alice"),
        "128.116.1.1",
        "Dallas, US",
        Some(19),
        100,
    );
    let other = make_history_entry(
        Some(2222),
        Some("norm-job"),
        Some("Regular World"),
        Some("Bob"),
        "128.116.1.2",
        "Seattle, US",
        Some(45),
        200,
    );
    state.toggle_server_favorite(&fav);
    state.set_server_note(&fav, "Best ping");
    state.server_history = vec![fav.clone(), other];

    let all_json_str = export_server_history_json(&state, false, false).expect("export all json");
    let all_val: Value = serde_json::from_str(&all_json_str).expect("parse all export json");
    assert_eq!(all_val["total_exported"], json!(2));
    assert_eq!(all_val["favorites_only"], json!(false));

    let export_path = sandbox.root().join("favorites_export.json");
    let exported_count =
        export_server_history_to_file(&export_path, &state, true, false, false)
            .expect("write favorites export json");
    assert_eq!(exported_count, 1);

    let back = read_json_file(&export_path).expect("read export json");
    assert_eq!(back["total_exported"], json!(1));
    assert_eq!(back["favorites_only"], json!(true));
    assert_eq!(back["entries"].as_array().unwrap().len(), 1);
    assert_eq!(back["entries"][0]["place_id"], json!(1818));
    assert_eq!(back["entries"][0]["note"], json!("Best ping"));
    assert_eq!(
        back["entries"][0]["roblox_web_url"],
        json!("https://www.roblox.com/games/1818")
    );
    assert_eq!(back["entries"][0]["place_job_pair"], json!("1818:fav-job"));
}

#[test]
fn t1_f20_04_server_history_csv_rfc4180_escaping_special_chars() {
    let sandbox = QolTestSandbox::with_prefix("t1_f20_04");
    let _harness = sandbox.enter_in_process_harness();

    let game_name = "Anime, \"Pro\" Arena";
    let location = "Tokyo, Japan";
    let note = "Note with \"quotes\", commas\nand newline";
    let entry = make_history_entry(
        Some(286090429),
        Some("job-csv-1"),
        Some(game_name),
        Some("CsvTester"),
        "128.116.50.88",
        location,
        Some(38),
        1_700_000_500,
    );

    let mut state = AppState::default();
    state.toggle_server_favorite(&entry);
    state.set_server_note(&entry, note);
    state.server_history = vec![entry];
    state.save().expect("save state with RFC 4180 special chars");

    let loaded = AppState::load_raw();
    assert_eq!(loaded.server_history.len(), 1);
    let saved_entry = &loaded.server_history[0];
    assert_eq!(saved_entry.display_game_name(), game_name);
    assert_eq!(saved_entry.location, location);
    assert_eq!(loaded.get_server_note(saved_entry), Some(note));

    let filtered = sort_and_filter_server_history(
        &loaded.server_history,
        &loaded,
        "Tokyo",
        ServerHistorySort::Newest,
        false,
    );
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].display_game_name(), game_name);

    let deep_uri = TrayCompanion::format_join_uri(286090429, Some("job-csv-1"));
    assert_eq!(
        LaunchParams::parse_quick_join_input("286090429:job-csv-1", None).unwrap(),
        deep_uri
    );
    assert_eq!(
        ServerTracker::format_server_ip_display("128.116.50.88", false),
        "128.116.50.88"
    );
    assert_eq!(
        ServerTracker::format_server_ip_display("128.116.50.88", true),
        "[Hidden by Privacy Mode]"
    );

    assert_eq!(escape_csv_field(game_name), "\"Anime, \"\"Pro\"\" Arena\"");
    assert_eq!(
        escape_csv_field(note),
        "\"Note with \"\"quotes\"\", commas\nand newline\""
    );

    let csv_in_mem = export_server_history_csv(&loaded, true, false);
    assert!(csv_in_mem.contains("\r\n"));
    assert!(csv_in_mem.starts_with("game_name,place_id,job_id,location,server_ip,"));

    let csv_path = sandbox.root().join("favorites_export.csv");
    let exported = export_server_history_to_file(&csv_path, &loaded, true, false, true)
        .expect("write CSV export file");
    assert_eq!(exported, 1);
    let csv_disk = fs::read_to_string(&csv_path).expect("read CSV export file");
    assert_eq!(csv_disk, csv_in_mem);
    assert!(csv_disk.contains("\"Anime, \"\"Pro\"\" Arena\""));
    assert!(csv_disk.contains("\"Note with \"\"quotes\"\", commas\nand newline\""));
}

#[test]
fn t1_f20_05_privacy_mode_export_respects_ip_masking() {
    let _sandbox = QolTestSandbox::with_prefix("t1_f20_05");
    assert_eq!(
        ServerTracker::format_server_ip_display("128.116.63.1", true),
        "[Hidden by Privacy Mode]"
    );
    assert_eq!(
        ServerTracker::format_server_ip_display("128.116.63.1", false),
        "128.116.63.1"
    );
}

// ============================================================================
// F21: Post-Launch HUD Re-Show & High-Ping Alert Threshold — 5 tests
// ============================================================================

#[test]
fn t1_f21_01_high_ping_threshold_config_roundtrip() {
    let sandbox = QolTestSandbox::with_prefix("t1_f21_01");
    let _env = sandbox.enter_in_process_env();

    let defaults = default_config_json();
    assert!(
        defaults.get("high_ping_alert_threshold_ms").is_some(),
        "AppConfig default JSON must define 'high_ping_alert_threshold_ms'"
    );

    let mut cfg_val = defaults;
    merge_json_fields(&mut cfg_val, &[("high_ping_alert_threshold_ms", json!(150))]);
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let loaded = AppConfig::load();
    let out = serde_json::to_value(&loaded).unwrap();
    assert_eq!(out["high_ping_alert_threshold_ms"], json!(150));
}

#[test]
fn t1_f21_02_active_server_state_loads_for_hud_reshow() {
    let sandbox = QolTestSandbox::with_prefix("t1_f21_02");
    let _harness = sandbox.enter_in_process_harness();

    let active = active_server_state_json(
        std::process::id(),
        "InGame",
        Some("128.116.48.3"),
        Some("Chicago, US"),
        Some(185),
        Some("job-hud-1"),
        Some(1818),
        now_unix_secs(),
    );
    write_json_file(&Paths::server_state_file(), &active).expect("write active_server.json");

    let loaded = ActiveServerState::load().expect("ActiveServerState::load should return Some");
    assert_eq!(loaded.status, ServerStatus::InGame);
    assert_eq!(loaded.ping_ms, Some(185));
    assert_eq!(loaded.place_id, Some(1818));
    assert_eq!(loaded.job_id.as_deref(), Some("job-hud-1"));

    let default_cfg = AppConfig::default();
    let (title, msg) = ActiveServerState::load_hud_reshow_payload(&default_cfg)
        .expect("ActiveServerState::load_hud_reshow_payload must return Some");
    assert_eq!(
        TrayCompanion::latest_hud_reshow_payload(&default_cfg),
        Some((title.clone(), msg.clone()))
    );
    let parsed = ParsedOverlayBanner::parse(&title, &msg);
    assert_eq!(parsed.kind, OverlayBannerKind::ServerConnected);
    assert_eq!(parsed.ping_ms, Some(185));
    assert!(TrayCompanion::CMD_SHOW_SERVER_HUD > 0);
    assert!(!filter_palette_indices("hud").is_empty());

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    // MainWindow::new() clears transient active_server.json when idle; re-write before Ctrl+Shift+H
    write_json_file(&Paths::server_state_file(), &active).expect("re-write active_server.json");
    let mut mods = ctrl_modifiers();
    mods.shift = true;
    let out = send_key_frame_tall(&ctx, &mut win, egui::Key::H, mods);
    let rendered = extract_egui_texts(&out);
    assert!(
        rendered.contains("Displayed Active Server HUD overlay"),
        "Ctrl+Shift+H must re-show Active Server HUD, got:\n{}",
        rendered
    );
}

#[test]
fn t1_f21_03_parsed_overlay_banner_extracts_server_location_ip_and_ping() {
    let _sandbox = QolTestSandbox::with_prefix("t1_f21_03");
    let title = "OxideStrap - Connected to Server";
    let message = "United States, Chicago, Illinois\nServer IP: 128.116.48.3 (192 ms)";
    let parsed = ParsedOverlayBanner::parse(title, message);

    assert_eq!(parsed.kind, OverlayBannerKind::ServerConnected);
    assert_eq!(parsed.badge_text, "SERVER CONNECTED");
    assert_eq!(parsed.headline, "United States, Chicago, Illinois");
    assert_eq!(parsed.detail, "128.116.48.3");
    assert_eq!(parsed.ping_ms, Some(192));

    assert!(is_high_ping_alert(Some(192), 150));
    assert!(!is_high_ping_alert(Some(150), 150));
    assert!(!is_high_ping_alert(Some(192), 0));
    assert!(!is_high_ping_alert(None, 150));

    let img = render_banner_to_rgba_image_with_options(
        title,
        message,
        1.0,
        0.85,
        OverlayOptions {
            high_ping_alert_threshold_ms: 150,
            ..Default::default()
        },
    );
    let red_alert_pixels = img
        .pixels()
        .filter(|px| px[3] > 200 && px[0] > 210 && px[1] < 110 && px[2] < 110)
        .count();
    assert!(
        red_alert_pixels > 80,
        "Expected red HIGH PING alert pixels when ping exceeds threshold, got {}",
        red_alert_pixels
    );
}

#[test]
fn t1_f21_04_parsed_overlay_banner_respects_privacy_masked_ip_and_ping() {
    let sandbox = QolTestSandbox::with_prefix("t1_f21_04");
    let _harness = sandbox.enter_in_process_harness();
    let active = active_server_state_json(
        std::process::id(),
        "InGame",
        Some("128.116.48.3"),
        Some("Germany, Frankfurt am Main"),
        Some(145),
        Some("job-priv-1"),
        Some(1818),
        now_unix_secs(),
    );
    write_json_file(&Paths::server_state_file(), &active).expect("write active_server.json");

    let mut cfg = AppConfig::default();
    cfg.hide_server_ip = true;
    cfg.high_ping_alert_threshold_ms = 120;
    cfg.save().expect("save config");

    let (title, msg) = ActiveServerState::load_hud_reshow_payload(&cfg)
        .expect("HUD payload must load with privacy masking");
    let parsed = ParsedOverlayBanner::parse(&title, &msg);

    assert_eq!(parsed.kind, OverlayBannerKind::ServerConnected);
    assert_eq!(parsed.detail, "[Hidden by Privacy Mode]");
    assert_eq!(parsed.ping_ms, Some(145));
    assert!(is_high_ping_alert(parsed.ping_ms, cfg.high_ping_alert_threshold_ms));

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let tab6 = send_key_frame_tall(&ctx, &mut win, egui::Key::Num6, ctrl_modifiers());
    let hud_pos = find_text_center(&tab6, "Server HUD & Alerts").expect("Server HUD & Alerts sub-tab");
    let out = click_pos_tall(&ctx, &mut win, hud_pos);
    let rendered = extract_egui_texts(&out);
    assert!(
        rendered.contains("Turn Red for High Ping Above:")
            && rendered.contains("Show Active Server Now (Ctrl+Shift+H)"),
        "Social & Profiles -> Server HUD & Alerts must render high-ping threshold and Show Active Server Now, got:\n{}",
        rendered
    );
}

#[test]
fn t1_f21_05_overlay_lifecycle_and_hud_reshow_ping_alert_wired() {
    let sandbox = QolTestSandbox::with_prefix("t1_f21_05");
    let _harness = sandbox.enter_in_process_harness();
    let mut life = OverlayLifecycle::new(4.5);
    assert!(life.step(0.14, false).is_some());
    let before_hover = life.remaining_ratio();
    let _ = life.step(1.0, true);
    assert!(
        (life.remaining_ratio() - before_hover).abs() < 1e-5,
        "Hovering must pause hold countdown"
    );

    life.trigger_click_dismiss();
    assert!(life.is_dismissing());
    assert!(life.step(0.25, false).is_none());

    let corners: BTreeSet<(i32, i32)> = [
        oxidestrap::config::OverlayPosition::TopLeft,
        oxidestrap::config::OverlayPosition::TopRight,
        oxidestrap::config::OverlayPosition::BottomLeft,
        oxidestrap::config::OverlayPosition::BottomRight,
    ]
    .into_iter()
    .map(|pos| compute_overlay_workarea_origin(0, 0, 1920, 1080, 432, 128, 1.0, pos))
    .collect();
    assert_eq!(corners.len(), 4);

    let mut cfg = AppConfig::default();
    cfg.high_ping_alert_threshold_ms = 140;
    assert!(TrayCompanion::latest_hud_reshow_payload(&cfg).is_none());

    let in_menu = active_server_state_json(
        std::process::id(),
        "InMenu",
        None,
        None,
        None,
        None,
        None,
        now_unix_secs(),
    );
    write_json_file(&Paths::server_state_file(), &in_menu).expect("write InMenu state");
    assert!(TrayCompanion::latest_hud_reshow_payload(&cfg).is_none());

    let in_game = active_server_state_json(
        std::process::id(),
        "InGame",
        Some("128.116.30.33"),
        Some("Tokyo, Japan"),
        Some(210),
        Some("job-hud-5"),
        Some(1818),
        now_unix_secs(),
    );
    write_json_file(&Paths::server_state_file(), &in_game).expect("write InGame state");
    let (title, msg) = TrayCompanion::latest_hud_reshow_payload(&cfg)
        .expect("TrayCompanion::latest_hud_reshow_payload must return Some when InGame");
    let alert_img = render_banner_to_rgba_image_with_options(
        &title,
        &msg,
        1.0,
        0.85,
        OverlayOptions {
            high_ping_alert_threshold_ms: cfg.high_ping_alert_threshold_ms,
            ..Default::default()
        },
    );
    let red_pixels = alert_img
        .pixels()
        .filter(|px| px[3] > 200 && px[0] > 210 && px[1] < 110 && px[2] < 110)
        .count();
    assert!(red_pixels > 80);

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let tab6 = send_key_frame_tall(&ctx, &mut win, egui::Key::Num6, ctrl_modifiers());
    let hud_pos = find_text_center(&tab6, "Server HUD & Alerts").expect("Server HUD & Alerts sub-tab");
    let out_int = click_pos_tall(&ctx, &mut win, hud_pos);
    assert!(extract_egui_texts(&out_int).contains("Show Active Server Now (Ctrl+Shift+H)"));

    write_json_file(&Paths::server_state_file(), &in_game).expect("re-write InGame state");
    let mut mods = ctrl_modifiers();
    mods.shift = true;
    let out_hud = send_key_frame_tall(&ctx, &mut win, egui::Key::H, mods);
    assert!(extract_egui_texts(&out_hud).contains("Displayed Active Server HUD overlay"));
}

// ============================================================================
// F22: Developer Console Error Badge, Jump-to-Error & Exclude Filters — 5 tests
// ============================================================================

#[test]
fn t1_f22_01_log_mirror_counts_errors_and_warnings_accurately() {
    let _sandbox = QolTestSandbox::with_prefix("t1_f22_01");
    let mirror = LogMirror::new();

    for i in 0..4 {
        mirror.push_entry(make_log_entry(LogLevel::Info, "[FLog::Output]", &format!("info {}", i), true));
    }
    for i in 0..2 {
        mirror.push_entry(make_log_entry(LogLevel::Warning, "[FLog::Http]", &format!("warn {}", i), true));
    }
    for i in 0..3 {
        mirror.push_entry(make_log_entry(LogLevel::Error, "[FLog::Graphics]", &format!("err {}", i), true));
    }

    assert_eq!(mirror.filter_entries("", Some(LogLevel::Error), None).len(), 3);
    assert_eq!(mirror.filter_entries("", Some(LogLevel::Warning), None).len(), 2);
}

#[test]
fn t1_f22_02_parse_log_line_classifies_modern_and_legacy_errors_warnings() {
    let _sandbox = QolTestSandbox::with_prefix("t1_f22_02");

    let m_err = parse_log_line("2026-12-02T02:00:00.100Z,1.0,1a,6,Error [FLog::Graphics] Device lost");
    assert_eq!(m_err.level, LogLevel::Error);
    assert_eq!(m_err.channel, "[FLog::Graphics]");

    let m_warn = parse_log_line("2026-12-02T02:00:00.200Z,2.0,1a,6,Warning [FLog::Http] Retry");
    assert_eq!(m_warn.level, LogLevel::Warning);
    assert_eq!(m_warn.channel, "[FLog::Http]");

    let l_err = parse_log_line("2026-12-02T02:00:00.300Z,3.0,1a,3 [Output] Nil attempt");
    assert_eq!(l_err.level, LogLevel::Error);
    assert_eq!(l_err.channel, "[Output]");

    let l_warn = parse_log_line("2026-12-02T02:00:00.400Z,4.0,1a,2 [FLog::Warning] Slow frame");
    assert_eq!(l_warn.level, LogLevel::Warning);
    assert_eq!(l_warn.channel, "[FLog::Warning]");
}

#[test]
fn t1_f22_03_error_index_navigation_over_filtered_entries() {
    let sandbox = QolTestSandbox::with_prefix("t1_f22_03");
    let _harness = sandbox.enter_in_process_harness();
    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();

    win.log_mirror()
        .push_entry(make_log_entry(LogLevel::Info, "[FLog::Output]", "boot", true));
    win.log_mirror()
        .push_entry(make_log_entry(LogLevel::Error, "[FLog::Output]", "err1", true));
    win.log_mirror()
        .push_entry(make_log_entry(LogLevel::Warning, "[FLog::Output]", "warn1", true));
    win.log_mirror()
        .push_entry(make_log_entry(LogLevel::Error, "[FLog::Graphics]", "err2", true));
    win.log_mirror()
        .push_entry(make_log_entry(LogLevel::Error, "[FLog::Network]", "err3", true));

    assert_eq!(win.log_mirror().error_and_warning_counts(), (3, 1));
    let entries = win.log_mirror().get_entries();
    let err_indices: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| e.level == LogLevel::Error)
        .map(|(i, _)| i)
        .collect();
    assert_eq!(err_indices, vec![1, 3, 4]);

    let out_dash = run_window_frame_with_size(
        &ctx,
        &mut win,
        Vec::new(),
        egui::Modifiers::NONE,
        egui::vec2(1280.0, 2600.0),
    );
    assert!(extract_egui_texts(&out_dash).contains("Console & Crashes [3E 1W]"));

    let out_dev = send_key_frame_tall(&ctx, &mut win, egui::Key::Num3, ctrl_modifiers());
    let dev_txt = extract_egui_texts(&out_dev);
    assert!(dev_txt.contains("Prev Error"));
    assert!(dev_txt.contains("Next Error"));
    assert!(dev_txt.contains("Err 0/3"));

    let next_pos = find_text_center(&out_dev, "Next Error").expect("Next Error button");
    let out_jump1 = click_pos_tall(&ctx, &mut win, next_pos);
    let txt_jump1 = extract_egui_texts(&out_jump1);
    assert!(txt_jump1.contains("Err 1/3"), "Expected Err 1/3:\n{}", txt_jump1);
    assert!(txt_jump1.contains("Jump to Latest"));

    let out_jump2 = click_pos_tall(&ctx, &mut win, next_pos);
    assert!(extract_egui_texts(&out_jump2).contains("Err 2/3"));

    let prev_pos = find_text_center(&out_jump2, "Prev Error").expect("Prev Error button");
    let out_back = click_pos_tall(&ctx, &mut win, prev_pos);
    assert!(extract_egui_texts(&out_back).contains("Err 1/3"));
}

#[test]
fn t1_f22_04_exclude_filter_drops_noisy_flog_channel() {
    let _sandbox = QolTestSandbox::with_prefix("t1_f22_04");
    let mirror = LogMirror::new();

    mirror.push_entry(make_log_entry(LogLevel::Info, "[FLog::Http]", "GET /asset 200", true));
    mirror.push_entry(make_log_entry(LogLevel::Info, "[FLog::Graphics]", "D3D11 init", true));
    mirror.push_entry(make_log_entry(LogLevel::Info, "[FLog::Network]", "RakNet ready", true));

    let filtered = mirror.filter_entries("-FLog::Http", None, None);
    assert_eq!(filtered.len(), 2);
    assert!(filtered.iter().all(|e| e.channel != "[FLog::Http]"));
}

#[test]
fn t1_f22_05_combined_positive_and_negative_exclude_term_filter() {
    let _sandbox = QolTestSandbox::with_prefix("t1_f22_05");
    let mirror = LogMirror::new();

    mirror.push_entry(make_log_entry(LogLevel::Info, "[FLog::Network]", "Connected to game", true));
    mirror.push_entry(make_log_entry(LogLevel::Info, "[FLog::Network]", "Heartbeat telemetry ping", true));

    let filtered = mirror.filter_entries("Network -telemetry", None, None);
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].message, "Connected to game");
}

// ============================================================================
// F23: Developer Console Engine Channel Filter Pills — 5 tests
// ============================================================================

#[test]
fn t1_f23_01_extracts_distinct_flog_channels_from_log_stream() {
    let sandbox = QolTestSandbox::with_prefix("t1_f23_01");
    let _harness = sandbox.enter_in_process_harness();
    let mirror = LogMirror::new();

    let mut parsed_entries = Vec::new();
    for ch in ["FLog::Network", "FLog::Graphics", "FLog::Http", "FLog::Output", "FLog::Network"] {
        let line = format_roblox_log_line("2026-12-02T02:00:00.000Z", 1.0, "10a", "Info", ch, "msg");
        let entry = parse_log_line(&line);
        mirror.push_entry(entry.clone());
        parsed_entries.push(entry);
    }

    let active = mirror.active_channels();
    assert_eq!(active.len(), 4);
    assert_eq!(active[0], ("[FLog::Network]".to_string(), 2));
    let distinct = mirror.distinct_channels();
    assert_eq!(distinct.len(), 4);
    assert!(distinct.contains(&"[FLog::Network]".to_string()));
    assert!(distinct.contains(&"[FLog::Graphics]".to_string()));
    assert!(distinct.contains(&"[FLog::Http]".to_string()));
    assert!(distinct.contains(&"[FLog::Output]".to_string()));

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    for entry in parsed_entries {
        win.log_mirror().push_entry(entry);
    }
    let out = send_key_frame_tall(&ctx, &mut win, egui::Key::Num3, ctrl_modifiers());
    let rendered = extract_egui_texts(&out);
    assert!(
        rendered.contains("Channels:")
            && rendered.contains("All")
            && rendered.contains("[FLog::Network] (2)")
            && rendered.contains("[FLog::Graphics] (1)"),
        "Developer Console must render FLog::* channel filter pills, got:\n{}",
        rendered
    );
}

#[test]
fn t1_f23_02_channel_filter_isolates_selected_engine_channel() {
    let sandbox = QolTestSandbox::with_prefix("t1_f23_02");
    let _harness = sandbox.enter_in_process_harness();
    let mirror = LogMirror::new();

    mirror.push_entry(make_log_entry(LogLevel::Info, "[FLog::Graphics]", "Swapchain ok", true));
    mirror.push_entry(make_log_entry(LogLevel::Info, "[FLog::Http]", "GET ok", true));
    mirror.push_entry(make_log_entry(LogLevel::Error, "[FLog::Graphics]", "Shader warn", true));

    let gfx = mirror.filter_entries("", None, Some("[FLog::Graphics]"));
    assert_eq!(gfx.len(), 2);
    assert!(gfx.iter().all(|e| e.channel == "[FLog::Graphics]"));

    let cs_opts = LogSearchOptions {
        case_sensitive: true,
        ..Default::default()
    };
    assert_eq!(
        mirror
            .filter_entries_advanced("Swapchain", &cs_opts)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        mirror
            .filter_entries_advanced("swapchain", &cs_opts)
            .unwrap()
            .len(),
        0
    );

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let out = send_key_frame(&ctx, &mut win, egui::Key::Num3, ctrl_modifiers());
    let rendered = extract_egui_texts(&out);
    let rendered_lower = rendered.to_ascii_lowercase();
    assert!(
        rendered_lower.contains("case") || rendered.contains("Aa"),
        "Developer Console (Ctrl+3) must render Case-Sensitive search toggle (M6), got:\n{}",
        rendered
    );
}

#[test]
fn t1_f23_03_in_game_luau_output_isolated_from_menu_chatter() {
    let sandbox = QolTestSandbox::with_prefix("t1_f23_03");
    let _harness = sandbox.enter_in_process_harness();
    let mirror = LogMirror::new();
    let mut in_game = false;

    let menu_line = format_roblox_log_line("2026-12-02T02:00:00.100Z", 1.0, "10a", "Info", "FLog::Output", "Menu noise");
    assert!(process_log_stream_line(&menu_line, &mut in_game).is_none());

    let join_line = format_roblox_log_line("2026-12-02T02:00:01.000Z", 2.0, "10a", "Info", "FLog::Network", "! Joining game 'abc' place 1818 at 128.116.50.10");
    if let Some(e) = process_log_stream_line(&join_line, &mut in_game) {
        mirror.push_entry(e);
    }

    let luau_line = format_roblox_log_line("2026-12-02T02:00:02.000Z", 3.0, "10a", "Info", "FLog::Output", "Player spawned");
    if let Some(e) = process_log_stream_line(&luau_line, &mut in_game) {
        mirror.push_entry(e);
    }

    let leave_line = format_roblox_log_line("2026-12-02T02:00:03.000Z", 4.0, "10a", "Info", "FLog::SingleSurfaceApp", "leaveUGCGameInternal");
    let _ = process_log_stream_line(&leave_line, &mut in_game);
    assert!(!in_game);

    let luau_only = mirror.filter_entries_with_options("", None, Some("[Output]"), false, true);
    assert_eq!(luau_only.len(), 1);
    assert_eq!(luau_only[0].message, "Player spawned");

    let rx_opts = LogSearchOptions {
        use_regex: true,
        ..Default::default()
    };
    let rx_hits = mirror
        .filter_entries_advanced(r"^Player\s+spawned$", &rx_opts)
        .expect("Valid regex must succeed");
    assert_eq!(rx_hits.len(), 1);
    assert_eq!(rx_hits[0].message, "Player spawned");
    assert!(mirror.filter_entries_advanced("[unclosed", &rx_opts).is_err());

    let ctx = create_headless_ctx();
    let mut win = MainWindow::new();
    let out = send_key_frame(&ctx, &mut win, egui::Key::Num3, ctrl_modifiers());
    let rendered = extract_egui_texts(&out);
    let rendered_lower = rendered.to_ascii_lowercase();
    assert!(
        rendered_lower.contains("regex") || rendered.contains(".*"),
        "Developer Console (Ctrl+3) must render Regex search toggle (M6), got:\n{}",
        rendered
    );
}

#[test]
fn t1_f23_04_live_log_mirror_tails_sandboxed_player_log_file() {
    let sandbox = QolTestSandbox::with_prefix("t1_f23_04");
    let _env = sandbox.enter_in_process_env();

    let lines = vec![
        format_roblox_log_line("2026-12-02T02:00:00.100Z", 1.0, "10a", "Info", "FLog::Network", "! Joining game 'abc' place 1818 at 128.116.50.10"),
        format_roblox_log_line("2026-12-02T02:00:01.200Z", 2.0, "10a", "Error", "FLog::Output", "Script error line"),
    ];
    write_roblox_log_file(
        &sandbox.roblox_logs_dir(),
        "0.650.0_20261202T020000Z_Player_777_last.log",
        &lines,
    )
    .expect("write player log");

    let mut mirror = LogMirror::new();
    mirror.set_target_filter(LogTargetFilter::PlayerOnly);
    mirror.start();

    let deadline = Instant::now() + Duration::from_secs(3);
    while mirror.len() < 2 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(25));
    }
    let count = mirror.len();
    let src_type = mirror.active_source_type();
    mirror.stop();

    assert!(count >= 2, "LogMirror should tail >= 2 entries, got {}", count);
    assert_eq!(src_type, LogSourceType::Player);
}

#[test]
fn t1_f23_05_target_filter_switches_between_player_and_studio_logs() {
    let sandbox = QolTestSandbox::with_prefix("t1_f23_05");
    let p_log = write_roblox_log_file(
        &sandbox.roblox_logs_dir(),
        "0.650.0_20261202T020000Z_Player_101_last.log",
        &[format_roblox_log_line("2026-12-02T02:00:00Z", 1.0, "1a", "Info", "FLog::Network", "p")],
    )
    .unwrap();
    let s_log = write_roblox_log_file(
        &sandbox.roblox_logs_dir(),
        "0.650.0_20261202T020001Z_Studio_202_last.log",
        &[format_roblox_log_line("2026-12-02T02:00:01Z", 1.0, "1a", "Info", "FLog::Studio", "s")],
    )
    .unwrap();

    assert_eq!(
        find_latest_roblox_log_with_filter(&sandbox.roblox_logs_dir(), LogTargetFilter::PlayerOnly),
        Some(p_log)
    );
    assert_eq!(
        find_latest_roblox_log_with_filter(&sandbox.roblox_logs_dir(), LogTargetFilter::StudioOnly),
        Some(s_log)
    );
}

// ============================================================================
// F24: Granular Discord Rich Presence Privacy Controls — 5 tests
// ============================================================================

#[test]
fn t1_f24_01_discord_privacy_config_fields_roundtrip_app_config() {
    let sandbox = QolTestSandbox::with_prefix("t1_f24_01");
    let _env = sandbox.enter_in_process_env();

    let defaults = default_config_json();
    for key in [
        "discord_hide_experience_name",
        "discord_hide_join_button",
        "discord_studio_detail",
        "discord_enable_studio_rpc",
    ] {
        assert!(
            defaults.get(key).is_some(),
            "AppConfig default JSON must define '{}'",
            key
        );
    }

    let mut cfg_val = defaults;
    merge_json_fields(
        &mut cfg_val,
        &[
            ("discord_hide_experience_name", json!(true)),
            ("discord_hide_join_button", json!(true)),
            ("discord_studio_detail", json!("Editing Place")),
            ("discord_enable_studio_rpc", json!(true)),
        ],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let loaded = AppConfig::load();
    let out = serde_json::to_value(&loaded).unwrap();
    assert_json_fields(
        &out,
        &[
            ("discord_hide_experience_name", json!(true)),
            ("discord_hide_join_button", json!(true)),
            ("discord_studio_detail", json!("Editing Place")),
            ("discord_enable_studio_rpc", json!(true)),
        ],
    );
}

#[test]
fn t1_f24_02_discord_default_client_id_and_enable_toggle_persisted() {
    let sandbox = QolTestSandbox::with_prefix("t1_f24_02");
    let _env = sandbox.enter_in_process_env();

    let mut cfg = AppConfig::default();
    assert_eq!(cfg.discord_client_id, DiscordRpc::DEFAULT_CLIENT_ID);
    cfg.enable_discord_rpc = false;
    cfg.save().expect("save config");

    let loaded = AppConfig::load();
    assert!(!loaded.enable_discord_rpc);
    assert_eq!(loaded.discord_client_id, DiscordRpc::DEFAULT_CLIENT_ID);
}

#[test]
fn t1_f24_03_hide_experience_name_and_join_button_privacy_policy_defaults() {
    let sandbox = QolTestSandbox::with_prefix("t1_f24_03");
    let _env = sandbox.enter_in_process_env();

    let mut cfg_val = default_config_json();
    let expected_client_id = AppConfig::default().discord_client_id;
    let expected_hide_ip = AppConfig::default().hide_server_ip;

    merge_json_fields(
        &mut cfg_val,
        &[
            ("discord_hide_experience_name", json!(true)),
            ("discord_hide_join_button", json!(true)),
        ],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");

    let loaded = AppConfig::load();
    assert_eq!(loaded.discord_client_id, expected_client_id);
    assert_eq!(loaded.hide_server_ip, expected_hide_ip);

    let out = serde_json::to_value(&loaded).unwrap();
    assert_eq!(out["discord_hide_experience_name"], json!(true));
    assert_eq!(out["discord_hide_join_button"], json!(true));
}

#[test]
fn t1_f24_04_studio_presence_detail_customization_and_place_extraction() {
    let sandbox = QolTestSandbox::with_prefix("t1_f24_04");
    let _env = sandbox.enter_in_process_env();

    let line = "! Joining game 'abc-987-xyz' place 4483381587 at 128.116.50.10";
    assert_eq!(ServerTracker::extract_place_id(line), Some(4483381587));
    assert_eq!(ServerTracker::extract_job_id(line).as_deref(), Some("abc-987-xyz"));

    let mut cfg_val = default_config_json();
    merge_json_fields(
        &mut cfg_val,
        &[("discord_studio_detail", json!("Building Custom Map"))],
    );
    write_json_file(&Paths::config_file(), &cfg_val).expect("write config.json");
    let loaded = AppConfig::load();
    let out = serde_json::to_value(&loaded).unwrap();
    assert_eq!(out["discord_studio_detail"], json!("Building Custom Map"));

    assert_eq!(DiscordRpc::effective_studio_detail(&loaded), "Building Custom Map");
    let studio_payload = DiscordRpc::build_studio_activity_payload(1234, 500, &loaded);
    assert_eq!(
        studio_payload["args"]["activity"]["details"],
        json!("Building Custom Map")
    );

    let mut privacy_cfg = loaded.clone();
    privacy_cfg.discord_hide_experience_name = true;
    privacy_cfg.discord_hide_join_button = true;
    let player_payload = DiscordRpc::build_player_activity_payload(
        1234,
        Some(4483381587),
        Some("Secret"),
        500,
        &privacy_cfg,
    );
    assert_eq!(
        player_payload["args"]["activity"]["details"],
        json!("Playing Roblox")
    );
    assert!(player_payload["args"]["activity"].get("buttons").is_none());

    // Early-return safety guard when studio_pid == 0
    DiscordRpc::run_studio_process_monitor(0, None, &loaded);
}

#[test]
fn t1_f24_05_discord_pipe_availability_check_non_blocking() {
    let sandbox = QolTestSandbox::with_prefix("t1_f24_05");
    let _pg = sandbox.enter_process_guard();

    let start = Instant::now();
    let _available = DiscordRpc::is_discord_pipe_available();
    let elapsed = start.elapsed();

    assert!(
        elapsed < Duration::from_millis(500),
        "Discord pipe availability check must be non-blocking, took {:?}",
        elapsed
    );
}
