//! OxideStrap Milestone M5 Integration Tests (Items 18-21)
//!
//! All tests run in isolated RAII sandboxes (`LocalAppDataSandbox` + `set_test_safety_guard(true)`)
//! and never touch live `%LocalAppData%\OxideStrap`, `%LocalAppData%\Roblox`,
//! `RobloxPlayerBeta.exe`, or `RobloxStudioBeta.exe`.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

use eframe::egui;

use oxidestrap::backup::{BackupManager, BackupPaths};
use oxidestrap::config::{AppConfig, AppState, ServerHistoryEntry, ServerHistorySort};
use oxidestrap::launcher::cleaner::{CleanOptions, RobloxCleaner};
use oxidestrap::launcher::process::{acquire_process_test_lock, set_test_safety_guard};
use oxidestrap::launcher::protocol::LaunchParams;
use oxidestrap::launcher::server_tracker::ActiveServerState;
use oxidestrap::tray::TrayCompanion;
use oxidestrap::ui::app::MainWindow;
use oxidestrap::ui::overlay_hud::{
    is_high_ping_alert, render_banner_to_rgba_image_with_options, OverlayOptions,
    ParsedOverlayBanner,
};
use oxidestrap::ui::style::StyleManager;
use oxidestrap::ui::tabs::server_history_panel::{
    escape_csv_field, export_server_history_csv, export_server_history_json,
    export_server_history_to_file, format_place_job_pair, format_roblox_web_url,
    sort_and_filter_server_history_with_filters,
};

static M5_SEQ: AtomicUsize = AtomicUsize::new(1);
static LOCALAPPDATA_ENV_LOCK: Mutex<()> = Mutex::new(());

struct LocalAppDataSandbox {
    _proc_guard: MutexGuard<'static, ()>,
    _env_guard: MutexGuard<'static, ()>,
    prev_localappdata: Option<String>,
    root: PathBuf,
    harness_sandbox: PathBuf,
}

impl LocalAppDataSandbox {
    fn new(tag: &str) -> Self {
        let proc_guard = acquire_process_test_lock();
        let env_guard = LOCALAPPDATA_ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let id = M5_SEQ.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "oxidestrap_m5_qol_{}_{}_{}",
            tag,
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("OxideStrap")).unwrap();
        fs::create_dir_all(root.join("Roblox").join("Versions")).unwrap();

        let harness_sandbox =
            std::env::temp_dir().join(format!("oxidestrap_test_sandbox_{}", std::process::id()));
        let _ = fs::remove_dir_all(&harness_sandbox);
        fs::create_dir_all(&harness_sandbox).unwrap();

        let prev_localappdata = std::env::var("LOCALAPPDATA").ok();
        std::env::set_var("LOCALAPPDATA", &root);
        set_test_safety_guard(true);

        Self {
            _proc_guard: proc_guard,
            _env_guard: env_guard,
            prev_localappdata,
            root,
            harness_sandbox,
        }
    }
}

impl Drop for LocalAppDataSandbox {
    fn drop(&mut self) {
        set_test_safety_guard(false);
        if let Some(ref prev) = self.prev_localappdata {
            std::env::set_var("LOCALAPPDATA", prev);
        } else {
            std::env::remove_var("LOCALAPPDATA");
        }
        let _ = fs::remove_dir_all(&self.root);
        let _ = fs::remove_dir_all(&self.harness_sandbox);
    }
}

fn collect_shape_texts(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
    match shape {
        egui::epaint::Shape::Vec(children) => {
            for child in children {
                collect_shape_texts(child, out);
            }
        }
        egui::epaint::Shape::Text(ts) => {
            out.push(ts.galley.text().to_string());
        }
        _ => {}
    }
}

fn extract_texts(out: &egui::FullOutput) -> String {
    let mut items = Vec::new();
    for clipped in &out.shapes {
        collect_shape_texts(&clipped.shape, &mut items);
    }
    items.join("\n")
}

fn ctrl_mods() -> egui::Modifiers {
    egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    }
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

fn click_text(
    ctx: &egui::Context,
    win: &mut MainWindow,
    prev_out: &egui::FullOutput,
    needle: &str,
) -> egui::FullOutput {
    let rect = prev_out
        .shapes
        .iter()
        .find_map(|c| find_text_rect_in_shape(&c.shape, needle))
        .unwrap_or_else(|| panic!("Could not find '{}' in rendered frame", needle));
    let pos = rect.center();
    let screen = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(1024.0, 2200.0),
    ));
    let mut down = egui::RawInput::default();
    down.screen_rect = screen;
    down.events = vec![
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
    ];
    let _ = ctx.run(down, |ctx| win.update_ui(ctx));
    let mut up = egui::RawInput::default();
    up.screen_rect = screen;
    up.events = vec![
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
    ];
    let _ = ctx.run(up, |ctx| win.update_ui(ctx));
    let mut next = egui::RawInput::default();
    next.screen_rect = screen;
    ctx.run(next, |ctx| win.update_ui(ctx))
}

fn send_key(
    ctx: &egui::Context,
    win: &mut MainWindow,
    key: egui::Key,
    modifiers: egui::Modifiers,
) -> egui::FullOutput {
    let screen = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(1024.0, 2200.0),
    ));
    let mut raw = egui::RawInput::default();
    raw.screen_rect = screen;
    raw.modifiers = modifiers;
    raw.events.push(egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    });
    let _ = ctx.run(raw, |ctx| win.update_ui(ctx));
    let mut frame_raw = egui::RawInput::default();
    frame_raw.screen_rect = screen;
    ctx.run(frame_raw, |ctx| win.update_ui(ctx))
}

#[test]
fn m5_item18_selective_and_auto_cleaner_with_tray_and_ui() {
    let sb = LocalAppDataSandbox::new("item18");

    // 1. Config defaults, legacy compat & extreme retention roundtrip
    let legacy: AppConfig = serde_json::from_str("{}").unwrap();
    assert!(legacy.clean_logs);
    assert!(legacy.clean_http_cache);
    assert!(legacy.clean_crash_dumps);
    assert_eq!(legacy.log_retention_days, 1);
    assert!(!legacy.auto_clean_on_launch);
    assert!(!legacy.auto_clean_on_exit);

    let mut cfg = AppConfig::default();
    cfg.clean_logs = true;
    cfg.clean_http_cache = false;
    cfg.clean_crash_dumps = true;
    cfg.log_retention_days = 0;
    cfg.auto_clean_on_launch = true;
    cfg.auto_clean_on_exit = true;
    let roundtrip: AppConfig =
        serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
    assert_eq!(roundtrip.log_retention_days, 0);
    assert!(!roundtrip.clean_http_cache);
    assert!(roundtrip.auto_clean_on_launch);
    assert!(roundtrip.auto_clean_on_exit);

    let max_opts = CleanOptions {
        log_retention_days: u32::MAX,
        ..Default::default()
    };
    assert_eq!(
        max_opts.log_max_age().as_secs(),
        (u32::MAX as u64) * 86_400
    );

    // 2. Sandbox cleaner isolation
    let roblox_root = sb.root.join("Roblox");
    fs::create_dir_all(roblox_root.join("logs")).unwrap();
    fs::create_dir_all(roblox_root.join("http")).unwrap();
    fs::create_dir_all(roblox_root.join("ClientSettings")).unwrap();

    let log_file = roblox_root.join("logs").join("session.log");
    let http_file = roblox_root.join("http").join("tex.bin");
    let dmp_file = roblox_root.join("crash.dmp");
    let settings_file = roblox_root
        .join("ClientSettings")
        .join("ClientAppSettings.json");
    fs::write(&log_file, b"log-content").unwrap();
    fs::write(&http_file, b"http-cache").unwrap();
    fs::write(&dmp_file, b"dump-content").unwrap();
    fs::write(&settings_file, r#"{"DFIntTaskSchedulerTargetFps":240}"#).unwrap();

    let report = RobloxCleaner::analyze_cache_with_config(Some(&roblox_root), &cfg);
    assert_eq!(report.stale_log_count, 1);
    assert_eq!(report.http_cache_count, 0);
    assert_eq!(report.crash_dump_count, 1);

    let res = RobloxCleaner::clean_with_config(Some(&roblox_root), &cfg);
    assert_eq!(res.files_deleted, 2);
    assert!(!log_file.exists());
    assert!(!dmp_file.exists());
    assert!(http_file.exists());
    assert!(settings_file.exists());

    // 3. Tray clean honors selective flags
    fs::write(&dmp_file, b"dump2").unwrap();
    cfg.clean_crash_dumps = false;
    let (tray_res_noop, _) =
        TrayCompanion::clean_cache_with_config_and_summary(Some(&roblox_root), &cfg);
    assert_eq!(tray_res_noop.files_deleted, 0);
    assert!(dmp_file.exists());

    cfg.clean_crash_dumps = true;
    let (tray_res_clean, summary) =
        TrayCompanion::clean_cache_with_config_and_summary(Some(&roblox_root), &cfg);
    assert_eq!(tray_res_clean.files_deleted, 1);
    assert!(summary.contains("Freed"));
    assert!(!dmp_file.exists());

    // 4. Auto-clean None safety under test harness, and Some(&roblox_root) executes
    assert!(RobloxCleaner::run_auto_clean_on_launch(None, &cfg).is_none());
    assert!(RobloxCleaner::run_auto_clean_on_exit(None, &cfg).is_none());
    fs::write(&log_file, b"auto-clean-log").unwrap();
    let auto_res = RobloxCleaner::run_auto_clean_on_launch(Some(&roblox_root), &cfg).unwrap();
    assert_eq!(auto_res.files_deleted, 1);
    assert!(!log_file.exists());

    // 5. Headless UI renders selective cleaner controls in Setup & Maintenance -> Cache & Storage (Ctrl+7)
    let ctx = egui::Context::default();
    StyleManager::setup_fonts(&ctx);
    let mut win = MainWindow::new();
    let out_tab7 = send_key(&ctx, &mut win, egui::Key::Num7, ctrl_mods());
    let out = click_text(&ctx, &mut win, &out_tab7, "[Cache & Storage]");
    let txt = extract_texts(&out);
    assert!(txt.contains("HTTP / Texture Cache"));
    assert!(txt.contains("Crash Dumps"));
    assert!(txt.contains("Log Retention Age:"));
    assert!(txt.contains("Auto-clean before Roblox launch"));
    assert!(txt.contains("Auto-clean after Roblox exit"));
}

#[test]
fn m5_item19_full_history_filters_visit_stats_and_ui_pagination() {
    let _sb = LocalAppDataSandbox::new("item19");

    // 1. Storage cap lifted beyond 25 + visit_count + best_ping_ms tracking
    assert!(AppState::MAX_SERVER_HISTORY >= 500);
    for i in 0..32u64 {
        AppState::record_server_history_with_user(
            &format!("198.51.100.{}", i + 1),
            "Tokyo, JP",
            Some(40 + i as u32),
            Some(7000 + i),
            Some(format!("job-hist-{}", i)),
            Some("PlayerOne".to_string()),
        );
    }
    let state_32 = AppState::load_raw();
    assert_eq!(state_32.server_history.len(), 32);

    // Revisit job-hist-0 multiple times with varying pings
    for p in [68, 21, 44] {
        AppState::record_server_history_with_user(
            "198.51.100.1",
            "Tokyo, JP",
            Some(p),
            Some(7000),
            Some("job-hist-0".to_string()),
            Some("PlayerOne".to_string()),
        );
    }
    let mut state = AppState::load_raw();
    let revisited = state
        .server_history
        .iter()
        .find(|e| e.job_id.as_deref() == Some("job-hist-0"))
        .unwrap()
        .clone();
    assert_eq!(revisited.visit_count, 4);
    assert_eq!(revisited.best_ping_ms, Some(21));
    assert_eq!(revisited.ping_ms, Some(44));

    // Probe updates best_ping_ms without bumping visit_count
    AppState::apply_server_history_probe_results(&[(
        revisited.entry_key(),
        Some(14),
        None,
        false,
    )]);
    state = AppState::load_raw();
    let probed = state
        .server_history
        .iter()
        .find(|e| e.job_id.as_deref() == Some("job-hist-0"))
        .unwrap()
        .clone();
    assert_eq!(probed.visit_count, 4);
    assert_eq!(probed.best_ping_ms, Some(14));
    assert_eq!(probed.ping_ms, Some(14));

    // Star favorite and filter by FavoritesOnly + MaxPing
    state.toggle_server_favorite(&probed);
    let fav_only = sort_and_filter_server_history_with_filters(
        &state.server_history,
        &state,
        "",
        ServerHistorySort::Newest,
        false,
        true,
        Some(14),
    );
    assert_eq!(fav_only.len(), 1);
    assert_eq!(fav_only[0].stable_id(), probed.stable_id());

    let fav_too_low = sort_and_filter_server_history_with_filters(
        &state.server_history,
        &state,
        "",
        ServerHistorySort::Newest,
        false,
        true,
        Some(13),
    );
    assert!(fav_too_low.is_empty());

    // 2. Headless UI loads state.json from sandbox and renders pagination + visit stats
    let ctx = egui::Context::default();
    StyleManager::setup_fonts(&ctx);
    let mut win = MainWindow::new();
    let out_paged = send_key(&ctx, &mut win, egui::Key::Num1, ctrl_mods());
    let txt_paged = extract_texts(&out_paged);
    assert!(txt_paged.contains("Show All (32)"));
    assert!(txt_paged.contains("Page 1 / 2"));
    assert!(txt_paged.contains("Visits: 4"));
    assert!(txt_paged.contains("Best: 14 ms"));
    assert!(txt_paged.contains("Favorites Only"));
    assert!(txt_paged.contains("Copy Web URL"));
    assert!(txt_paged.contains("Copy placeId:jobId"));
    assert!(txt_paged.contains("Export JSON..."));
    assert!(txt_paged.contains("Export CSV..."));
}

#[test]
fn m5_item20_export_json_csv_links_and_backup_roundtrip() {
    let sb = LocalAppDataSandbox::new("item20");

    assert_eq!(
        format_roblox_web_url(1818),
        "https://www.roblox.com/games/1818"
    );
    let pair = format_place_job_pair(1818, Some("job-exp-1"));
    assert_eq!(pair, "1818:job-exp-1");
    assert_eq!(
        LaunchParams::parse_quick_join_input(&pair, None).unwrap(),
        "roblox://experiences/start?placeId=1818&gameInstanceId=job-exp-1"
    );

    // RFC 4180 CSV escaping preserves formula chars & doubles quotes
    assert_eq!(escape_csv_field("=CMD|'calc'!A0"), "=CMD|'calc'!A0");
    assert_eq!(
        escape_csv_field("Alpha, \"Pro\"\nRow"),
        "\"Alpha, \"\"Pro\"\"\nRow\""
    );

    let mut state = AppState::default();
    let fav = ServerHistoryEntry {
        place_id: Some(1818),
        job_id: Some("job-exp-1".to_string()),
        game_name: Some("Anime, \"Pro\" Arena".to_string()),
        username: Some("Tester".to_string()),
        server_ip: "203.0.113.77".to_string(),
        location: "Tokyo, Japan".to_string(),
        ping_ms: Some(29),
        timestamp: 1000,
        visit_count: 5,
        best_ping_ms: Some(18),
    };
    let other = ServerHistoryEntry {
        place_id: Some(2020),
        job_id: Some("job-other-2".to_string()),
        game_name: Some("Other Game".to_string()),
        username: None,
        server_ip: "198.51.100.55".to_string(),
        location: "Dallas, US".to_string(),
        ping_ms: Some(90),
        timestamp: 900,
        visit_count: 1,
        best_ping_ms: Some(90),
    };
    state.favorite_servers.insert(fav.stable_id());
    state.set_server_note(&fav, "=SUM(1,1)\nLine2");
    state.server_history = vec![fav, other];

    // Favorites-only privacy-masked exports
    let json_path = sb.root.join("favs.json");
    let csv_path = sb.root.join("favs.csv");
    let count_j = export_server_history_to_file(&json_path, &state, true, true, false).unwrap();
    let count_c = export_server_history_to_file(&csv_path, &state, true, true, true).unwrap();
    assert_eq!(count_j, 1);
    assert_eq!(count_c, 1);

    let json_raw = fs::read_to_string(&json_path).unwrap();
    let json_val: serde_json::Value = serde_json::from_str(&json_raw).unwrap();
    assert_eq!(json_val["total_exported"], 1);
    assert_eq!(json_val["entries"][0]["visit_count"], 5);
    assert_eq!(json_val["entries"][0]["best_ping_ms"], 18);
    assert_eq!(
        json_val["entries"][0]["server_ip"],
        "[Hidden by Privacy Mode]"
    );

    let csv_raw = fs::read_to_string(&csv_path).unwrap();
    assert!(csv_raw.contains("\r\n"));
    assert!(csv_raw.contains("\"=SUM(1,1)\nLine2\""));
    assert!(!csv_raw.contains("203.0.113.77"));
    assert!(!csv_raw.contains("198.51.100.55"));

    // Empty favorites export stays valid
    let empty_state = AppState::default();
    let empty_json = export_server_history_json(&empty_state, true, false).unwrap();
    let empty_val: serde_json::Value = serde_json::from_str(&empty_json).unwrap();
    assert_eq!(empty_val["total_exported"], 0);
    let empty_csv = export_server_history_csv(&empty_state, true, false);
    assert!(empty_csv.starts_with("game_name,place_id,"));

    // Backup roundtrip preserves visit_count & best_ping_ms
    let paths_a = BackupPaths::for_sandbox_dir(&sb.root.join("BackupA"));
    let paths_b = BackupPaths::for_sandbox_dir(&sb.root.join("BackupB"));
    fs::create_dir_all(&paths_a.profiles_dir).unwrap();
    fs::create_dir_all(&paths_a.mods_dir).unwrap();
    let mut cfg = AppConfig::default();
    cfg.high_ping_alert_threshold_ms = 175;
    cfg.log_retention_days = 7;
    let zip_path = sb.root.join("m5_backup.zip");
    BackupManager::export_full_backup_in(&paths_a, &cfg, &state, &zip_path).unwrap();
    let (restored_cfg, restored_state, _) =
        BackupManager::import_full_backup_in(&paths_b, &AppConfig::default(), &zip_path).unwrap();
    assert_eq!(restored_cfg.high_ping_alert_threshold_ms, 175);
    assert_eq!(restored_cfg.log_retention_days, 7);
    assert_eq!(restored_state.server_history[0].visit_count, 5);
    assert_eq!(restored_state.server_history[0].best_ping_ms, Some(18));
}

#[test]
fn m5_item21_hud_reshow_and_high_ping_alert_threshold() {
    let _sb = LocalAppDataSandbox::new("item21");

    // 1. Threshold boundary checks
    assert!(!is_high_ping_alert(Some(500), 0));
    assert!(!is_high_ping_alert(None, 150));
    assert!(!is_high_ping_alert(Some(120), 120));
    assert!(is_high_ping_alert(Some(121), 120));

    // 2. ActiveServerState HUD re-show payload & Overlay rasterization (in sandboxed LOCALAPPDATA)
    let mut cfg = AppConfig::default();
    cfg.high_ping_alert_threshold_ms = 120;
    cfg.hide_server_ip = false;
    cfg.save().unwrap();

    assert!(ActiveServerState::load_hud_reshow_payload(&cfg).is_none());
    ActiveServerState::set_in_menu(Some(std::process::id()));
    assert!(ActiveServerState::load_hud_reshow_payload(&cfg).is_none());

    ActiveServerState::set_in_game(
        "203.0.113.99",
        "Singapore, SG",
        Some(185),
        Some(std::process::id()),
    );
    let (title, msg) = ActiveServerState::load_hud_reshow_payload(&cfg).unwrap();
    let parsed = ParsedOverlayBanner::parse(&title, &msg);
    assert_eq!(parsed.ping_ms, Some(185));
    assert_eq!(parsed.headline, "Singapore, SG");

    let img = render_banner_to_rgba_image_with_options(
        &title,
        &msg,
        1.0,
        0.9,
        OverlayOptions {
            high_ping_alert_threshold_ms: cfg.high_ping_alert_threshold_ms,
            ..Default::default()
        },
    );
    let red_pixels = img
        .pixels()
        .filter(|px| px[3] > 200 && px[0] > 210 && px[1] < 110 && px[2] < 110)
        .count();
    assert!(red_pixels > 80);

    // Privacy mask applied on HUD re-show
    cfg.hide_server_ip = true;
    let (_, masked_msg) = ActiveServerState::load_hud_reshow_payload(&cfg).unwrap();
    assert!(masked_msg.contains("[Hidden by Privacy Mode]"));
    assert!(!masked_msg.contains("203.0.113.99"));

    // Record high-ping server entry into state.json for Dashboard verification
    AppState::record_server_history_with_user(
        "203.0.113.99",
        "Singapore, SG",
        Some(185),
        Some(1818),
        Some("job-highping".to_string()),
        None,
    );

    // 3. Headless MainWindow: Social & Profiles -> Server HUD & Alerts (Ctrl+6), Dashboard [HIGH PING] (Ctrl+1), and Ctrl+Shift+H
    let ctx = egui::Context::default();
    StyleManager::setup_fonts(&ctx);
    let mut win = MainWindow::new();
    let out_int_tab = send_key(&ctx, &mut win, egui::Key::Num6, ctrl_mods());
    let out_int = click_text(&ctx, &mut win, &out_int_tab, "[Server HUD & Alerts]");
    let txt_int = extract_texts(&out_int);
    assert!(txt_int.contains("Turn Red for High Ping Above:"));
    assert!(txt_int.contains("Show Active Server Now (Ctrl+Shift+H)"));

    let out_dash = send_key(&ctx, &mut win, egui::Key::Num1, ctrl_mods());
    let txt_dash = extract_texts(&out_dash);
    assert!(txt_dash.contains("[HIGH PING]"));

    // MainWindow::new() clears transient active_server.json when idle; set active session before Ctrl+Shift+H
    ActiveServerState::set_in_game(
        "203.0.113.99",
        "Singapore, SG",
        Some(185),
        Some(std::process::id()),
    );

    let out_hud = send_key(
        &ctx,
        &mut win,
        egui::Key::H,
        egui::Modifiers {
            ctrl: true,
            shift: true,
            command: true,
            ..Default::default()
        },
    );
    let txt_hud = extract_texts(&out_hud);
    assert!(
        txt_hud.contains("Displayed Active Server HUD overlay"),
        "Expected HUD status message, got:\n{}",
        txt_hud
    );
}
