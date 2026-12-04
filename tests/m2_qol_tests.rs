//! OxideStrap Milestone M2 Integration Tests (Items 6–11 + Deadlock Fix)
//!
//! All tests run in isolated RAII sandboxes (temp dirs + `Software\OxideStrapTest\...`
//! registry subkeys + `TEST_SAFETY_GUARD`) and never touch live `%LocalAppData%\OxideStrap`,
//! `%LocalAppData%\Roblox`, live Windows Startup (`HKCU\...\Run`), `RobloxPlayerBeta.exe`,
//! or `RobloxStudioBeta.exe`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

use eframe::egui;

use oxidestrap::config::{
    sanitize_ui_scale, AppConfig, AppState, AutoProfileRestoreState, Paths, ServerHistoryEntry,
    ServerStatus, StartupTab, UI_SCALE_PRESETS, UNLIMITED_FPS,
};
use oxidestrap::installer::registry::{RegistryManager, TRAY_STARTUP_VALUE_NAME};
use oxidestrap::launcher::process::{
    acquire_process_test_lock, close_session_by_pid, find_roblox_pids, focus_window_by_pid,
    set_mock_roblox_pids, set_test_safety_guard,
};
use oxidestrap::launcher::server_tracker::{ActiveServerState, RobloxSession};
use oxidestrap::profiles::{BuiltInPreset, ProfileManager};
use oxidestrap::tray::{TrayCompanion, TrayProfileAction};
use oxidestrap::ui::app::MainWindow;
use oxidestrap::ui::style::StyleManager;

static M2_SEQ: AtomicUsize = AtomicUsize::new(1);
static LOCALAPPDATA_ENV_LOCK: Mutex<()> = Mutex::new(());

struct LocalAppDataSandbox {
    _proc_guard: MutexGuard<'static, ()>,
    _guard: MutexGuard<'static, ()>,
    prev_localappdata: Option<String>,
    root: PathBuf,
    harness_sandbox: PathBuf,
}

impl LocalAppDataSandbox {
    fn new(tag: &str) -> Self {
        let proc_guard = acquire_process_test_lock();
        let guard = LOCALAPPDATA_ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        set_mock_roblox_pids(None);
        set_test_safety_guard(true);
        let id = M2_SEQ.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "oxidestrap_m2_qol_{}_{}_{}",
            tag,
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("OxideStrap").join("profiles")).unwrap();
        let harness_sandbox = std::env::temp_dir()
            .join(format!("oxidestrap_test_sandbox_{}", std::process::id()));
        let _ = fs::remove_dir_all(&harness_sandbox);
        fs::create_dir_all(&harness_sandbox).unwrap();

        let prev_localappdata = std::env::var("LOCALAPPDATA").ok();
        std::env::set_var("LOCALAPPDATA", &root);

        Self {
            _proc_guard: proc_guard,
            _guard: guard,
            prev_localappdata,
            root,
            harness_sandbox,
        }
    }
}

impl Drop for LocalAppDataSandbox {
    fn drop(&mut self) {
        set_mock_roblox_pids(None);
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

struct IsolatedTestRegGuard {
    subkey: String,
}

impl IsolatedTestRegGuard {
    fn new(tag: &str) -> Self {
        let seq = M2_SEQ.fetch_add(1, Ordering::SeqCst);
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

impl Drop for IsolatedTestRegGuard {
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

#[test]
fn test_m2_item6_tray_submenus_profile_switch_and_clean_cache() {
    let sb = LocalAppDataSandbox::new("item6");

    let mut cfg = AppConfig::default();
    cfg.active_profile_name = Some("CompSaved".to_string());
    cfg.place_profile_rules.insert(1818, "CompSaved".to_string());
    cfg.hide_server_ip = true;
    cfg.save().unwrap();

    let mut saved_cfg = AppConfig::default();
    saved_cfg.target_fps = 144;
    ProfileManager::save_profile("CompSaved", &saved_cfg).unwrap();

    let fav = ServerHistoryEntry {
        place_id: Some(1818),
        job_id: Some("job-fav-xyz".to_string()),
        game_name: Some("Speed & Obby".to_string()),
        server_ip: "198.51.100.77".to_string(),
        location: "Frankfurt, DE".to_string(),
        ping_ms: Some(22),
        username: Some("Tester".to_string()),
        timestamp: 5000,
        ..Default::default()
    };
    let mut state = AppState::default();
    state.favorite_servers.insert(fav.stable_id());
    state.server_history = vec![fav];

    let saved = ProfileManager::list_profiles();
    let model = TrayCompanion::build_dynamic_menu_model(&cfg, &state, &saved);
    assert_eq!(model.profiles.len(), 5);
    assert!(model.profiles[4].checked);
    assert_eq!(model.favorites.len(), 1);
    assert_eq!(
        model.favorites[0].uri,
        "roblox://experiences/start?placeId=1818&gameInstanceId=job-fav-xyz"
    );
    assert!(!model.favorites[0].label.contains("198.51.100.77"));
    assert!(TrayCompanion::escape_win32_menu_label(&model.favorites[0].label).contains("&&"));

    TrayCompanion::apply_profile_action(&TrayProfileAction::BuiltIn(
        BuiltInPreset::CompetitiveFps,
    ))
    .unwrap();
    let reloaded = AppConfig::load();
    assert_eq!(reloaded.target_fps, UNLIMITED_FPS);
    assert_eq!(
        reloaded.place_profile_rules.get(&1818).map(String::as_str),
        Some("CompSaved")
    );

    let cache_dir = sb.root.join("RobloxCache");
    fs::create_dir_all(cache_dir.join("logs")).unwrap();
    fs::create_dir_all(cache_dir.join("ClientSettings")).unwrap();
    fs::write(cache_dir.join("logs").join("old.dmp"), b"crashdump").unwrap();
    fs::write(
        cache_dir.join("ClientSettings").join("ClientAppSettings.json"),
        b"{}",
    )
    .unwrap();

    let (clean_res, summary) = TrayCompanion::clean_cache_with_summary(Some(&cache_dir));
    assert_eq!(clean_res.files_deleted, 1);
    assert!(summary.contains("Freed"));
    assert!(cache_dir
        .join("ClientSettings")
        .join("ClientAppSettings.json")
        .is_file());
}

#[test]
fn test_m2_item7_tray_startup_registry_isolated_subkey() {
    let guard = IsolatedTestRegGuard::new("M2Item7");
    let exe = Path::new(r"C:\Users\Test User\AppData\Local\OxideStrap\OxideStrap.exe");

    assert_eq!(TRAY_STARTUP_VALUE_NAME, "OxideStrapTray");
    assert!(!RegistryManager::is_tray_startup_enabled_in_subkey(&guard.subkey));

    RegistryManager::set_tray_startup_in_subkey(&guard.subkey, exe).unwrap();
    assert!(RegistryManager::is_tray_startup_enabled_in_subkey(&guard.subkey));
    assert_eq!(
        RegistryManager::query_tray_startup_command_in_subkey(&guard.subkey).as_deref(),
        Some(r#""C:\Users\Test User\AppData\Local\OxideStrap\OxideStrap.exe" --tray"#)
    );

    RegistryManager::remove_tray_startup_in_subkey(&guard.subkey).unwrap();
    assert!(!RegistryManager::is_tray_startup_enabled_in_subkey(&guard.subkey));
    RegistryManager::remove_tray_startup_in_subkey(&guard.subkey).unwrap();
}

#[test]
fn test_m2_item8_per_session_close_and_auto_profile_restore() {
    let _sb = LocalAppDataSandbox::new("item8");
    let p1 = std::process::id(); // live PID so auto_profile_restore keeps active_pids until closed
    let p2 = 91002u32;
    set_mock_roblox_pids(Some(vec![p1, p2]));

    assert!(!focus_window_by_pid(0));
    assert!(!focus_window_by_pid(p1));

    let mut original_cfg = AppConfig::default();
    original_cfg.target_fps = 120;
    let mut active_cfg = AppConfig::default();
    active_cfg.target_fps = UNLIMITED_FPS;
    active_cfg.save().unwrap();

    let mut state = AppState::default();
    state.auto_profile_restore = Some(AutoProfileRestoreState {
        original_config: original_cfg,
        active_pids: vec![p1, p2],
        pending_launcher_pids: Vec::new(),
        last_applied_profile: Some("Arena".to_string()),
    });
    state.save().unwrap();

    let s1 = RobloxSession {
        pid: p1,
        username: Some("PlayerOne".to_string()),
        server_ip: Some("203.0.113.1".to_string()),
        server_location: Some("Tokyo".to_string()),
        ping_ms: Some(25),
        job_id: Some("job-p1".to_string()),
        place_id: Some(1818),
        status: ServerStatus::InGame,
        updated_at: 1000,
        ..Default::default()
    };
    let s2 = RobloxSession {
        pid: p2,
        username: Some("PlayerTwo".to_string()),
        server_ip: Some("203.0.113.2".to_string()),
        server_location: Some("London".to_string()),
        ping_ms: Some(45),
        job_id: Some("job-p2".to_string()),
        place_id: Some(920587237),
        status: ServerStatus::InGame,
        updated_at: 1001,
        ..Default::default()
    };
    let mut sessions = std::collections::HashMap::new();
    sessions.insert(p1, s1);
    sessions.insert(p2, s2);
    let active_state = ActiveServerState {
        pid: Some(p1),
        status: ServerStatus::InGame,
        updated_at: 1001,
        sessions,
        ..Default::default()
    };
    let state_path = Paths::server_state_file();
    if let Some(parent) = state_path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(&state_path, serde_json::to_string(&active_state).unwrap()).unwrap();

    let read_active = || -> Option<ActiveServerState> {
        fs::read_to_string(&state_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
    };

    assert!(close_session_by_pid(p2));
    assert_eq!(find_roblox_pids(), vec![p1]);
    let remaining = read_active().expect("p1 must remain in active_server.json");
    assert_eq!(remaining.sessions.len(), 1);
    assert!(remaining.sessions.contains_key(&p1));
    assert!(AppState::load_raw().auto_profile_restore.is_some());

    assert!(close_session_by_pid(p1));
    assert!(!state_path.exists());
    assert!(AppState::load_raw().auto_profile_restore.is_none());
    assert_eq!(AppConfig::load().target_fps, 120);
}

#[test]
fn test_m2_item9_and_item10_window_ergonomics_scale_and_density() {
    let _sb = LocalAppDataSandbox::new("item9_10");

    assert_eq!(
        MainWindow::sanitize_captured_window_geometry(-32000.0, -32000.0, 780.0, 580.0),
        None
    );
    assert_eq!(
        MainWindow::sanitize_captured_window_geometry(-1500.0, 80.0, 800.0, 600.0),
        Some((-1500.0, 80.0, 800.0, 600.0))
    );

    let mut cfg = AppConfig::default();
    cfg.startup_tab = StartupTab::RememberLast;
    cfg.last_active_tab = Some("Themes".to_string());
    cfg.ui_scale = 1.25;
    cfg.compact_density = true;
    cfg.autosave_enabled = false;
    cfg.save().unwrap();

    assert!((sanitize_ui_scale(999.0) - 1.25).abs() < 1e-5);
    assert!((sanitize_ui_scale(-5.0) - 1.0).abs() < 1e-5);
    assert_eq!(UI_SCALE_PRESETS, [0.90, 1.00, 1.15, 1.25]);

    let ctx = egui::Context::default();
    StyleManager::setup_fonts(&ctx);
    let mut win = MainWindow::new();
    for _ in 0..2 {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(780.0, 580.0),
                )),
                ..Default::default()
            },
            |ctx| {
                win.update_ui(ctx);
            },
        );
    }

    assert!((ctx.zoom_factor() - 1.25).abs() < 1e-4);
    assert!(!ctx.style().interaction.selectable_labels);
    let compact_spacing_y = ctx.style().spacing.item_spacing.y;

    let normal_ctx = egui::Context::default();
    StyleManager::apply_ui_scale_and_density(&normal_ctx, 1.0, false);
    assert!(compact_spacing_y < normal_ctx.style().spacing.item_spacing.y);

    // Ensure startup tab restored Themes cleanly by checking persisted last_active_tab
    assert_eq!(
        AppConfig::load().last_active_tab.as_deref(),
        Some("Themes")
    );
    let _ = fs::remove_dir_all(Paths::oxidestrap_dir());
}

#[test]
fn test_m2_item11_global_hotkeys_and_ctrl_f_deadlock_fix() {
    let _sb = LocalAppDataSandbox::new("item11");

    let mut cfg = AppConfig::default();
    cfg.startup_tab = StartupTab::FastFlags;
    cfg.save().unwrap();

    let ctx = egui::Context::default();
    StyleManager::setup_fonts(&ctx);
    let mut win = MainWindow::new();

    let send_key = |ctx: &egui::Context, win: &mut MainWindow, key: egui::Key, shift: bool| {
        let mods = egui::Modifiers {
            ctrl: true,
            shift,
            ..Default::default()
        };
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(780.0, 580.0),
                )),
                modifiers: mods,
                events: vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: mods,
                }],
                ..Default::default()
            },
            |ctx| {
                win.update_ui(ctx);
            },
        );
    };

    // Ctrl+F on FastFlags must complete immediately without RwLock deadlock
    send_key(&ctx, &mut win, egui::Key::F, false);

    // Ctrl+3 switches to DeveloperConsole and persists last_active_tab
    send_key(&ctx, &mut win, egui::Key::Num3, false);
    assert_eq!(
        AppConfig::load().last_active_tab.as_deref(),
        Some("DeveloperConsole")
    );

    // Ctrl+F on DeveloperConsole must also complete without deadlock
    send_key(&ctx, &mut win, egui::Key::F, false);

    // Ctrl+1 switches to Dashboard; Ctrl+F with empty history does not deadlock
    send_key(&ctx, &mut win, egui::Key::Num1, false);
    assert_eq!(
        AppConfig::load().last_active_tab.as_deref(),
        Some("Dashboard")
    );
    send_key(&ctx, &mut win, egui::Key::F, false);
}
