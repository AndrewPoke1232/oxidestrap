//! OxideStrap Milestone M6 Integration & Headless UI Tests (Items 22-24)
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
use oxidestrap::config::{AppConfig, AppState, Paths};
use oxidestrap::launcher::log_watcher::{
    parse_log_line, LogEntry, LogLevel, LogMirror, LogSearchOptions,
};
use oxidestrap::launcher::process::{acquire_process_test_lock, set_test_safety_guard};
use oxidestrap::rpc::discord::DiscordRpc;
use oxidestrap::ui::app::MainWindow;
use oxidestrap::ui::style::StyleManager;

static M6_SEQ: AtomicUsize = AtomicUsize::new(1);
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
        let id = M6_SEQ.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "oxidestrap_m6_qol_{}_{}_{}",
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

fn collect_shape_texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Rect)>) {
    match shape {
        egui::epaint::Shape::Vec(children) => {
            for child in children {
                collect_shape_texts(child, out);
            }
        }
        egui::epaint::Shape::Text(ts) => {
            let rect = ts.galley.rect.translate(ts.pos.to_vec2());
            out.push((ts.galley.text().to_string(), rect));
        }
        _ => {}
    }
}

fn extract_texts(out: &egui::FullOutput) -> String {
    let mut items = Vec::new();
    for clipped in &out.shapes {
        collect_shape_texts(&clipped.shape, &mut items);
    }
    items
        .into_iter()
        .map(|(t, _)| t)
        .collect::<Vec<_>>()
        .join("\n")
}

fn find_text_center(out: &egui::FullOutput, needle: &str) -> Option<egui::Pos2> {
    let mut items = Vec::new();
    for clipped in &out.shapes {
        collect_shape_texts(&clipped.shape, &mut items);
    }
    items
        .into_iter()
        .find(|(t, _)| t.contains(needle))
        .map(|(_, rect)| rect.center())
}

fn ctrl_mods() -> egui::Modifiers {
    egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    }
}

fn run_frame(ctx: &egui::Context, win: &mut MainWindow) -> egui::FullOutput {
    let mut raw = egui::RawInput::default();
    raw.screen_rect = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(1280.0, 900.0),
    ));
    ctx.run(raw, |ctx| win.update_ui(ctx))
}

fn send_key(
    ctx: &egui::Context,
    win: &mut MainWindow,
    key: egui::Key,
    modifiers: egui::Modifiers,
) -> egui::FullOutput {
    let screen = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(1280.0, 900.0),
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
    run_frame(ctx, win)
}

fn click_pos(ctx: &egui::Context, win: &mut MainWindow, pos: egui::Pos2) -> egui::FullOutput {
    let screen = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(1280.0, 900.0),
    ));
    let mut raw = egui::RawInput::default();
    raw.screen_rect = screen;
    raw.events.push(egui::Event::PointerMoved(pos));
    raw.events.push(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::default(),
    });
    raw.events.push(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::default(),
    });
    let _ = ctx.run(raw, |ctx| win.update_ui(ctx));
    run_frame(ctx, win)
}

fn type_text(ctx: &egui::Context, win: &mut MainWindow, text: &str) -> egui::FullOutput {
    let screen = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(1280.0, 900.0),
    ));
    let mut raw = egui::RawInput::default();
    raw.screen_rect = screen;
    raw.events.push(egui::Event::Text(text.to_string()));
    let _ = ctx.run(raw, |ctx| win.update_ui(ctx));
    run_frame(ctx, win)
}

fn make_entry(level: LogLevel, channel: &str, message: &str) -> LogEntry {
    LogEntry {
        timestamp: "2026-12-03T01:00:00.000Z".to_string(),
        uptime_sec: Some(1.0),
        thread_id: Some(0x1a),
        level,
        channel: channel.to_string(),
        message: message.to_string(),
        raw: format!("{} {} {}", level.as_str(), channel, message),
        in_game: true,
    }
}

#[test]
fn m6_item22_23_log_mirror_summary_exclude_case_and_regex() {
    let _sb = LocalAppDataSandbox::new("log_mirror");
    let mirror = LogMirror::with_capacity(64);

    assert_eq!(mirror.error_and_warning_counts(), (0, 0));
    assert!(mirror.active_channels().is_empty());

    mirror.push_entry(make_entry(LogLevel::Info, "[FLog::Graphics]", "Direct3D11 Vulkan Ready"));
    mirror.push_entry(make_entry(LogLevel::Warning, "[FLog::Http]", "Slow HTTP retry 1"));
    mirror.push_entry(make_entry(LogLevel::Error, "[FLog::Http]", "HTTP 503 failed"));
    mirror.push_entry(make_entry(LogLevel::Error, "[FLog::Output]", "Workspace.Combat:12: nil error"));
    mirror.push_entry(make_entry(LogLevel::Info, "[FLog::Network]", "Connected to telemetry server"));

    // Generation-cached counts and sorted active channels
    assert_eq!(mirror.error_and_warning_counts(), (2, 1));
    assert_eq!(
        mirror.active_channels(),
        vec![
            ("[FLog::Http]".to_string(), 2),
            ("[FLog::Graphics]".to_string(), 1),
            ("[FLog::Network]".to_string(), 1),
            ("[FLog::Output]".to_string(), 1),
        ]
    );
    assert_eq!(mirror.distinct_channels().len(), 4);

    // Exclude filters in standard filter_entries
    let no_http = mirror.filter_entries("-FLog::Http", None, None);
    assert_eq!(no_http.len(), 3);
    assert!(no_http.iter().all(|e| e.channel != "[FLog::Http]"));

    let connected_no_telemetry = mirror.filter_entries("Connected -telemetry", None, None);
    assert!(connected_no_telemetry.is_empty());

    let http_not_retry = mirror.filter_entries("Http -retry", None, None);
    assert_eq!(http_not_retry.len(), 1);
    assert_eq!(http_not_retry[0].message, "HTTP 503 failed");

    // Case-sensitive mode
    let cs_opts = LogSearchOptions {
        case_sensitive: true,
        ..Default::default()
    };
    assert_eq!(
        mirror.filter_entries_advanced("Vulkan", &cs_opts).unwrap().len(),
        1
    );
    assert_eq!(
        mirror.filter_entries_advanced("vulkan", &cs_opts).unwrap().len(),
        0
    );

    // Regex mode (valid & invalid)
    let rx_opts = LogSearchOptions {
        use_regex: true,
        case_sensitive: false,
        ..Default::default()
    };
    assert_eq!(
        mirror
            .filter_entries_advanced(r"HTTP\s+(500|503)", &rx_opts)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        mirror
            .filter_entries_advanced(r"^Direct3D\d{2}", &rx_opts)
            .unwrap()
            .len(),
        1
    );
    for malformed in ["[unclosed", "(?bad)", "*+?", "\\", "a{5,2}"] {
        assert!(mirror.filter_entries_advanced(malformed, &rx_opts).is_err());
    }

    // Legacy line parser sanity
    let parsed = parse_log_line("2026-12-03T01:00:00Z,1.0,1a,6,Error [FLog::Graphics] Lost device");
    assert_eq!(parsed.level, LogLevel::Error);
    assert_eq!(parsed.channel, "[FLog::Graphics]");
}

#[test]
fn m6_item22_23_headless_dev_console_badge_jump_pills_and_regex_ui() {
    let _sb = LocalAppDataSandbox::new("dev_console_ui");
    let ctx = egui::Context::default();
    StyleManager::setup_fonts(&ctx);
    let mut win = MainWindow::new();

    // Push 2 errors, 1 warning across distinct FLog channels
    win.log_mirror()
        .push_entry(make_entry(LogLevel::Info, "[FLog::Graphics]", "Direct3D11 init"));
    win.log_mirror()
        .push_entry(make_entry(LogLevel::Error, "[FLog::Http]", "First error HTTP 500"));
    win.log_mirror()
        .push_entry(make_entry(LogLevel::Warning, "[FLog::Network]", "Latency spike"));
    win.log_mirror()
        .push_entry(make_entry(LogLevel::Error, "[FLog::Output]", "Second error nil"));

    // 1. Tab badge shows [2E 1W] even while on Dashboard
    let out_dash = run_frame(&ctx, &mut win);
    let dash_txt = extract_texts(&out_dash);
    assert!(
        dash_txt.contains("Developer Console [2E 1W]"),
        "Expected live [2E 1W] tab badge, got:\n{}",
        dash_txt
    );

    // 2. Switch to Developer Console (Ctrl+3)
    let out_dev = send_key(&ctx, &mut win, egui::Key::Num3, ctrl_mods());
    let dev_txt = extract_texts(&out_dev);
    assert!(dev_txt.contains("Prev Error"));
    assert!(dev_txt.contains("Next Error"));
    assert!(dev_txt.contains("Err 0/2"));
    assert!(dev_txt.contains("Aa Case"));
    assert!(dev_txt.contains(".* Regex"));
    assert!(dev_txt.contains("[FLog::Http] (1)"));
    assert!(dev_txt.contains("[FLog::Graphics] (1)"));

    // 3. Click Next Error -> Err 1/2, click Next Error -> Err 2/2, click Prev Error -> Err 1/2
    let next_pos = find_text_center(&out_dev, "Next Error").expect("Next Error button");
    let out_jump1 = click_pos(&ctx, &mut win, next_pos);
    let txt_jump1 = extract_texts(&out_jump1);
    assert!(txt_jump1.contains("Err 1/2"), "Expected Err 1/2:\n{}", txt_jump1);
    assert!(
        txt_jump1.contains("Jump to Latest"),
        "Jump-to-Error must disable auto-scroll"
    );

    let out_jump2 = click_pos(&ctx, &mut win, next_pos);
    assert!(extract_texts(&out_jump2).contains("Err 2/2"));

    let prev_pos = find_text_center(&out_jump2, "Prev Error").expect("Prev Error button");
    let out_jump_back = click_pos(&ctx, &mut win, prev_pos);
    assert!(extract_texts(&out_jump_back).contains("Err 1/2"));

    // 4. Click channel pill [FLog::Http] -> filters down to 1 row (only 1 error)
    let http_pill = find_text_center(&out_jump_back, "[FLog::Http] (1)").expect("Http pill");
    let out_pill = click_pos(&ctx, &mut win, http_pill);
    let txt_pill = extract_texts(&out_pill);
    assert!(txt_pill.contains("First error HTTP 500"));
    assert!(!txt_pill.contains("Direct3D11 init"));

    // Click "All" channel pill to reset channel filter
    let all_pill = find_text_center(&out_pill, "All").expect("All pill");
    let out_all = click_pos(&ctx, &mut win, all_pill);

    // 5. Enable .* Regex and type invalid regex "[unclosed" via Ctrl+F -> shows inline "Invalid regex:"
    let regex_btn = find_text_center(&out_all, ".* Regex").expect("Regex button");
    let _out_rx = click_pos(&ctx, &mut win, regex_btn);
    let _ = send_key(&ctx, &mut win, egui::Key::F, ctrl_mods());
    let out_bad_rx = type_text(&ctx, &mut win, "[unclosed");
    let txt_bad_rx = extract_texts(&out_bad_rx);
    assert!(
        txt_bad_rx.contains("Invalid regex:"),
        "Expected inline Invalid regex feedback, got:\n{}",
        txt_bad_rx
    );

    // Clear search and test Case-Sensitive toggle ("Aa Case")
    let clear_pos = find_text_center(&out_bad_rx, "Clear").expect("Clear button");
    let out_cleared = click_pos(&ctx, &mut win, clear_pos);
    let out_no_rx = click_pos(&ctx, &mut win, find_text_center(&out_cleared, ".* Regex").unwrap());
    let case_btn = find_text_center(&out_no_rx, "Aa Case").expect("Aa Case button");
    let _out_cs = click_pos(&ctx, &mut win, case_btn);
    let _ = send_key(&ctx, &mut win, egui::Key::F, ctrl_mods());
    let out_cs_miss = type_text(&ctx, &mut win, "direct3d11");
    let txt_cs_miss = extract_texts(&out_cs_miss);
    assert!(
        !txt_cs_miss.contains("Direct3D11 init"),
        "Case-sensitive search 'direct3d11' must not match 'Direct3D11 init', got:\n{}",
        txt_cs_miss
    );

    // 6. Pure 7-bit ASCII check on src/ui/app.rs
    let app_src = include_str!("../src/ui/app.rs");
    assert_eq!(
        app_src.chars().filter(|c| !c.is_ascii()).count(),
        0,
        "src/ui/app.rs must remain 100% 7-bit ASCII"
    );
}

#[test]
fn m6_item24_discord_privacy_config_builders_backup_and_ui() {
    let sb = LocalAppDataSandbox::new("discord_privacy");

    // 1. Legacy JSON deserializes with exact M6 defaults
    let legacy: AppConfig = serde_json::from_str("{}").unwrap();
    assert!(!legacy.discord_hide_experience_name);
    assert!(!legacy.discord_hide_join_button);
    assert_eq!(legacy.discord_studio_detail, "");
    assert!(legacy.discord_enable_studio_rpc);

    // 2. Pure Discord payload builders
    let mut cfg = AppConfig::default();
    let p_open =
        DiscordRpc::build_player_activity_payload(10, Some(1818), Some("Super Place"), 500, &cfg);
    assert_eq!(p_open["args"]["activity"]["details"], "Playing Super Place");
    assert_eq!(
        p_open["args"]["activity"]["buttons"][0]["url"],
        "https://www.roblox.com/games/1818"
    );

    cfg.discord_hide_experience_name = true;
    cfg.discord_hide_join_button = false;
    let p_no_name =
        DiscordRpc::build_player_activity_payload(10, Some(1818), Some("Hidden"), 500, &cfg);
    assert_eq!(p_no_name["args"]["activity"]["details"], "Playing Roblox");
    assert!(p_no_name["args"]["activity"].get("buttons").is_some());

    cfg.discord_hide_experience_name = false;
    cfg.discord_hide_join_button = true;
    let p_no_btn =
        DiscordRpc::build_player_activity_payload(10, Some(1818), Some("Visible"), 500, &cfg);
    assert_eq!(p_no_btn["args"]["activity"]["details"], "Playing Visible");
    assert!(p_no_btn["args"]["activity"].get("buttons").is_none());

    cfg.discord_hide_experience_name = true;
    cfg.discord_hide_join_button = true;
    let p_lockdown =
        DiscordRpc::build_player_activity_payload(10, Some(1818), Some("Secret"), 500, &cfg);
    assert_eq!(p_lockdown["args"]["activity"]["details"], "Playing Roblox");
    assert!(p_lockdown["args"]["activity"].get("buttons").is_none());

    // Studio detail fallback + custom + UTF-8 cap
    cfg.discord_studio_detail = "   ".to_string();
    assert_eq!(
        DiscordRpc::effective_studio_detail(&cfg),
        "Editing in Roblox Studio"
    );
    cfg.discord_studio_detail = "Private Studio Build".to_string();
    let studio_payload = DiscordRpc::build_studio_activity_payload(20, 600, &cfg);
    assert_eq!(
        studio_payload["args"]["activity"]["details"],
        "Private Studio Build"
    );
    assert_eq!(studio_payload["args"]["activity"]["state"], "Roblox Studio");
    assert!(studio_payload["args"]["activity"].get("buttons").is_none());

    // 3. Config save + BackupManager roundtrip preserves whitespace/Unicode & all M6 fields
    cfg.discord_studio_detail = "Editing \u{1F680} ".repeat(50);
    cfg.discord_enable_studio_rpc = false;
    cfg.save().unwrap();
    let reloaded = AppConfig::load();
    assert!(reloaded.discord_hide_experience_name);
    assert!(reloaded.discord_hide_join_button);
    assert_eq!(reloaded.discord_studio_detail, cfg.discord_studio_detail);
    assert!(!reloaded.discord_enable_studio_rpc);

    let paths_a = BackupPaths::for_sandbox_dir(&sb.root.join("BackupA"));
    let paths_b = BackupPaths::for_sandbox_dir(&sb.root.join("BackupB"));
    fs::create_dir_all(&paths_a.profiles_dir).unwrap();
    fs::create_dir_all(&paths_a.mods_dir).unwrap();
    let zip_path = sb.root.join("m6_backup.zip");
    BackupManager::export_full_backup_in(&paths_a, &reloaded, &AppState::default(), &zip_path)
        .unwrap();
    let (restored_cfg, _, _) =
        BackupManager::import_full_backup_in(&paths_b, &AppConfig::default(), &zip_path).unwrap();
    assert!(restored_cfg.discord_hide_experience_name);
    assert!(restored_cfg.discord_hide_join_button);
    assert_eq!(restored_cfg.discord_studio_detail, reloaded.discord_studio_detail);
    assert!(!restored_cfg.discord_enable_studio_rpc);

    // 4. Read-only Studio monitor exits cleanly on PID 0
    DiscordRpc::run_studio_process_monitor(0, None, &reloaded);
    assert!(Paths::config_file().is_file());

    // 5. Headless Integrations UI renders Discord privacy & Studio controls
    let ctx = egui::Context::default();
    StyleManager::setup_fonts(&ctx);
    let mut win = MainWindow::new();
    let out_int = send_key(&ctx, &mut win, egui::Key::Num6, ctrl_mods());
    let txt_int = extract_texts(&out_int);
    assert!(txt_int.contains("Privacy: Hide Experience Name"));
    assert!(txt_int.contains("Privacy: Hide Discord 'View Place' / Join Button"));
    assert!(txt_int.contains("Enable Roblox Studio Rich Presence"));
    assert!(txt_int.contains("Studio Presence Detail:"));
}
