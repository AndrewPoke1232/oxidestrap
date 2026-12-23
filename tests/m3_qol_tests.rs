//! OxideStrap Milestone M3 Integration Tests (Items 12–14)
//!
//! All tests run in isolated RAII sandboxes (`LocalAppDataSandbox` + `set_test_safety_guard(true)`)
//! and never touch live `%LocalAppData%\OxideStrap`, `%LocalAppData%\Roblox`,
//! `RobloxPlayerBeta.exe`, or `RobloxStudioBeta.exe`.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

use eframe::egui;
use serde_json::{json, Value};

use oxidestrap::config::{AppConfig, Paths, StartupTab};
use oxidestrap::fastflags::catalog::{
    FastFlagFilterState, FlagCatalog, FlagCategory, FlagScope, OnlineFlagCatalog,
};
use oxidestrap::fastflags::manager::{
    FastFlagManager, FastFlagUndoHistory, FlagSyncDiffStatus,
};
use oxidestrap::fastflags::presets::{
    preset_matches_query, ENGINEERING_PRESETS, PRESET_MICROPROFILER, PRESET_WIREFRAME,
};
use oxidestrap::launcher::process::{acquire_process_test_lock, set_test_safety_guard};
use oxidestrap::ui::app::MainWindow;
use oxidestrap::ui::style::StyleManager;

static M3_SEQ: AtomicUsize = AtomicUsize::new(1);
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
        let id = M3_SEQ.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "oxidestrap_m3_qol_{}_{}_{}",
            tag,
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("OxideStrap").join("profiles")).unwrap();
        fs::create_dir_all(root.join("Roblox").join("ClientSettings")).unwrap();

        let harness_sandbox = std::env::temp_dir()
            .join(format!("oxidestrap_test_sandbox_{}", std::process::id()));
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

fn collect_shape_texts(
    shape: &egui::epaint::Shape,
    out: &mut Vec<(String, egui::Rect)>,
) {
    match shape {
        egui::epaint::Shape::Vec(children) => {
            for child in children {
                collect_shape_texts(child, out);
            }
        }
        egui::epaint::Shape::Text(ts) => {
            out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
        }
        _ => {}
    }
}

fn extract_texts(out: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
    let mut items = Vec::new();
    for clipped in &out.shapes {
        collect_shape_texts(&clipped.shape, &mut items);
    }
    items
}

fn joined_text(out: &egui::FullOutput) -> String {
    extract_texts(out)
        .into_iter()
        .map(|(t, _)| t)
        .collect::<Vec<_>>()
        .join("\n")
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

fn send_key(
    ctx: &egui::Context,
    win: &mut MainWindow,
    size: egui::Vec2,
    key: egui::Key,
    modifiers: egui::Modifiers,
) -> egui::FullOutput {
    run_frame(
        ctx,
        win,
        size,
        vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }],
        modifiers,
    )
}

fn click_text_matching(
    ctx: &egui::Context,
    win: &mut MainWindow,
    size: egui::Vec2,
    last_out: &egui::FullOutput,
    needle: &str,
) -> egui::FullOutput {
    let items = extract_texts(last_out);
    let (_, rect) = items
        .iter()
        .find(|(t, _)| t.contains(needle))
        .unwrap_or_else(|| {
            panic!(
                "Could not find UI text containing '{}' in frame:\n{}",
                needle,
                joined_text(last_out)
            )
        });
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

#[test]
fn test_m3_item12_unified_search_ctrl_f_focus_and_cross_section_filtering() {
    let _sb = LocalAppDataSandbox::new("item12_unified");
    let mut cfg = AppConfig::default();
    cfg.startup_tab = StartupTab::FastFlags;
    cfg.autosave_enabled = false;
    cfg.save().unwrap();

    let ctx = egui::Context::default();
    StyleManager::setup_fonts(&ctx);
    let mut win = MainWindow::new();
    let size = egui::vec2(1000.0, 2600.0);

    // Warm frame & Ctrl+F focuses Unified FastFlags Search
    let _ = run_frame(&ctx, &mut win, size, vec![], egui::Modifiers::NONE);
    let ctrl = egui::Modifiers {
        ctrl: true,
        ..Default::default()
    };
    let focused_out = send_key(&ctx, &mut win, size, egui::Key::F, ctrl);
    assert!(
        ctx.memory(|m| m.focused()).is_some(),
        "Ctrl+F on FastFlags tab must focus the Unified FastFlags Search input"
    );
    assert!(joined_text(&focused_out).contains("Unified FastFlags Search:"));

    // Type "wireframe" into the focused Unified FastFlags Search input
    let wire_out = run_frame(
        &ctx,
        &mut win,
        size,
        vec![egui::Event::Text("wireframe".to_string())],
        egui::Modifiers::NONE,
    );
    let wire_txt = joined_text(&wire_out);
    assert!(wire_txt.contains("Matches:"));
    // Non-matching sections are hidden on Visual Tuning
    assert!(!wire_txt.contains("[Section 1] Framerate Limiter"));
    assert!(!wire_txt.contains("[Section 5] Interface & Avatar Tuning"));
    // Switch to FastFlags Editor & Sync to verify preset + catalog filtering with the shared search query
    let wire_editor_out = click_text_matching(&ctx, &mut win, size, &wire_out, "[FastFlags Editor & Sync]");
    let wire_editor_txt = joined_text(&wire_editor_out);
    assert!(wire_editor_txt.contains("Wireframe Rendering"));
    assert!(!wire_editor_txt.contains("Gray Studio Skybox"));

    // Switch back to Visual Tuning, clear, and search for a visual toggle underlying flag ("FFlagDisablePostFx")
    let out_vis = click_text_matching(&ctx, &mut win, size, &wire_editor_out, "[FPS & Visual Tuning]");
    let out_cleared = click_text_matching(&ctx, &mut win, size, &out_vis, "Clear");
    assert!(joined_text(&out_cleared).contains("[Section 1] Framerate Limiter"));

    let _ = send_key(&ctx, &mut win, size, egui::Key::F, ctrl);
    let postfx_out = run_frame(
        &ctx,
        &mut win,
        size,
        vec![egui::Event::Text("FFlagDisablePostFx".to_string())],
        egui::Modifiers::NONE,
    );
    let postfx_txt = joined_text(&postfx_out);
    assert!(postfx_txt.contains("[Section 3] Performance, Textures & Anti-Aliasing"));
    assert!(postfx_txt.contains("Disable Post-Processing"));
    let postfx_ed_out = click_text_matching(&ctx, &mut win, size, &postfx_out, "[FastFlags Editor & Sync]");
    let postfx_ed_txt = joined_text(&postfx_ed_out);
    assert!(postfx_ed_txt.contains("+ Disable PostFX"));
    assert!(postfx_ed_txt.contains("FFlagDisablePostFx"));

    // Search for an unmatched query -> explicit empty-match feedback in all 3 areas
    let out_vis2 = click_text_matching(&ctx, &mut win, size, &postfx_ed_out, "[FPS & Visual Tuning]");
    let out_cleared2 = click_text_matching(&ctx, &mut win, size, &out_vis2, "Clear");
    let _ = send_key(&ctx, &mut win, size, egui::Key::F, ctrl);
    let empty_out = run_frame(
        &ctx,
        &mut win,
        size,
        vec![egui::Event::Text("zzzz_no_match_999".to_string())],
        egui::Modifiers::NONE,
    );
    let empty_txt = joined_text(&empty_out);
    assert!(empty_txt.contains("No visual toggles or sections match 'zzzz_no_match_999'"));
    let empty_ed_out = click_text_matching(&ctx, &mut win, size, &empty_out, "[FastFlags Editor & Sync]");
    let empty_ed_txt = joined_text(&empty_ed_out);
    assert!(empty_ed_txt.contains("No Quick or Engineering presets match 'zzzz_no_match_999'"));
    assert!(empty_ed_txt.contains("No catalog FastFlags match 'zzzz_no_match_999'"));
    let _ = out_cleared2;
}

#[test]
fn test_m3_item12_unified_search_combines_with_category_and_scope_pills() {
    let _sb = LocalAppDataSandbox::new("item12_pills");
    let mut cfg = AppConfig::default();
    cfg.startup_tab = StartupTab::FastFlags;
    cfg.save().unwrap();

    // Unit verification on ENGINEERING_PRESETS & FastFlagFilterState
    let preset_hits: Vec<_> = ENGINEERING_PRESETS
        .iter()
        .filter(|p| preset_matches_query(p, "microprofiler 1338"))
        .collect();
    assert_eq!(preset_hits.len(), 1);
    assert_eq!(preset_hits[0].id, PRESET_MICROPROFILER);

    let curated = OnlineFlagCatalog::fallback_curated();
    let mut filter = FastFlagFilterState::default();
    filter.update_if_needed(
        &curated,
        "vulkan",
        Some(FlagCategory::Graphics),
        Some(FlagScope::Shared),
    );
    assert!(!filter.matching_indices.is_empty());
    for &idx in &filter.matching_indices {
        assert_eq!(curated[idx].category, FlagCategory::Graphics);
        assert_eq!(curated[idx].scope, FlagScope::Shared);
        assert!(curated[idx].name.to_ascii_lowercase().contains("vulkan"));
    }

    // Headless UI verification combining unified search with Category & Scope pills
    let ctx = egui::Context::default();
    StyleManager::setup_fonts(&ctx);
    let mut win = MainWindow::new();
    let size = egui::vec2(1000.0, 2600.0);
    let ctrl = egui::Modifiers {
        ctrl: true,
        ..Default::default()
    };

    let init_out = run_frame(&ctx, &mut win, size, vec![], egui::Modifiers::NONE);
    let ed_out = click_text_matching(&ctx, &mut win, size, &init_out, "[FastFlags Editor & Sync]");
    let out_cat = click_text_matching(&ctx, &mut win, size, &ed_out, "Graphics");
    let out_scope = click_text_matching(&ctx, &mut win, size, &out_cat, "Shared");
    let _ = send_key(&ctx, &mut win, size, egui::Key::F, ctrl);
    let vulkan_out = run_frame(
        &ctx,
        &mut win,
        size,
        vec![egui::Event::Text("vulkan".to_string())],
        egui::Modifiers::NONE,
    );
    let vulkan_txt = joined_text(&vulkan_out);
    assert!(vulkan_txt.contains("FFlagDebugGraphicsPreferVulkan"));
    assert!(!vulkan_txt.contains("Catalog of All Available FastFlags (Showing 0 "));
    let _ = out_scope;
    assert!(!FlagCatalog::search("vulkan").is_empty());
}

#[test]
fn test_m3_item13_undo_redo_across_presets_format_and_ctrl_shortcuts() {
    let _sb = LocalAppDataSandbox::new("item13_undo");
    let mut cfg = AppConfig::default();
    cfg.startup_tab = StartupTab::FastFlags;
    cfg.target_fps = 240;
    cfg.autosave_enabled = true;
    cfg.save().unwrap();

    // Pure FastFlagUndoHistory state machine invariants
    let mut h = FastFlagUndoHistory::with_capacity("{\"A\":1}".to_string(), 4);
    assert!(!h.record("{\"A\":1}"));
    assert!(h.record("{\"A\":2}"));
    assert!(h.record("{\"A\":3}"));
    assert!(h.record("{\"A\":4}"));
    assert!(h.record("{\"A\":5}"));
    assert_eq!(h.len(), 4);
    assert_eq!(h.undo(), Some("{\"A\":4}"));
    assert!(h.record("{\"A\":9}"));
    assert!(!h.can_redo());

    let ctx = egui::Context::default();
    StyleManager::setup_fonts(&ctx);
    let mut win = MainWindow::new();
    let size = egui::vec2(1000.0, 2600.0);
    let ctrl = egui::Modifiers {
        ctrl: true,
        ..Default::default()
    };

    let read_player_disk = || -> Value {
        let content = fs::read_to_string(Paths::roblox_client_settings_file()).unwrap();
        serde_json::from_str(&FastFlagManager::strip_json_comments(&content)).unwrap()
    };

    let out0 = run_frame(&ctx, &mut win, size, vec![], egui::Modifiers::NONE);

    // 1. Click "144 FPS" button in Section 1
    let out1 = click_text_matching(&ctx, &mut win, size, &out0, "144 FPS");
    assert_eq!(read_player_disk()["DFIntTaskSchedulerTargetFps"], json!(144));

    // 2. Switch to FastFlags Editor & Sync and click "+ Wireframe Rendering" Engineering Preset
    let out1_ed = click_text_matching(&ctx, &mut win, size, &out1, "[FastFlags Editor & Sync]");
    let out2 = click_text_matching(&ctx, &mut win, size, &out1_ed, "+ Wireframe Rendering");
    assert_eq!(
        read_player_disk()["FFlagDebugRenderingSetWireframe"],
        json!(true)
    );
    let out2_next = run_frame(&ctx, &mut win, size, vec![], egui::Modifiers::NONE);
    assert!(joined_text(&out2_next).contains("[Active]"));

    // 3. Click Undo (Ctrl+Z) button -> reverts Wireframe while keeping 144 FPS
    let out3 = click_text_matching(&ctx, &mut win, size, &out2_next, "Undo (Ctrl+Z)");
    let disk_after_undo1 = read_player_disk();
    assert!(disk_after_undo1.get("FFlagDebugRenderingSetWireframe").is_none());
    assert_eq!(disk_after_undo1["DFIntTaskSchedulerTargetFps"], json!(144));

    // 4. Send Ctrl+Z keyboard shortcut -> reverts 144 FPS back to 240 FPS
    let out4 = send_key(&ctx, &mut win, size, egui::Key::Z, ctrl);
    assert_eq!(read_player_disk()["DFIntTaskSchedulerTargetFps"], json!(240));
    assert!(joined_text(&out4).contains("Undid FastFlags editor change."));

    // 5. Send Ctrl+Y -> redoes 144 FPS; Redo button -> redoes Wireframe
    let out5 = send_key(&ctx, &mut win, size, egui::Key::Y, ctrl);
    assert_eq!(read_player_disk()["DFIntTaskSchedulerTargetFps"], json!(144));
    let _out6 = click_text_matching(&ctx, &mut win, size, &out5, "Redo (Ctrl+Y)");
    assert_eq!(
        read_player_disk()["FFlagDebugRenderingSetWireframe"],
        json!(true)
    );
    let _ = out2;
    let _ = out3;
    assert_eq!(PRESET_WIREFRAME, "wireframe_mode");
}

#[test]
fn test_m3_item13_import_diff_preview_modal_confirm_cancel_and_drag_drop() {
    let _sb = LocalAppDataSandbox::new("item13_import_diff");
    let mut cfg = AppConfig::default();
    cfg.startup_tab = StartupTab::FastFlags;
    cfg.target_fps = 240;
    cfg.autosave_enabled = true;
    cfg.save().unwrap();
    FastFlagManager::save_from_json(r#"{"DFIntTaskSchedulerTargetFps": 240}"#, &mut cfg, None)
        .unwrap();

    let import_path = _sb.root.join("incoming_flags.json");
    fs::write(
        &import_path,
        r#"{
            // Nested ClientAppSettings format
            "ClientAppSettings": {
                "DFIntTaskSchedulerTargetFps": 360,
                "FFlagDebugSkyGray": "True"
            }
        }"#,
    )
    .unwrap();

    let ctx = egui::Context::default();
    StyleManager::setup_fonts(&ctx);
    let mut win = MainWindow::new();
    let size = egui::vec2(1000.0, 2600.0);
    let ctrl = egui::Modifiers {
        ctrl: true,
        ..Default::default()
    };

    let read_player_disk = || -> Value {
        let content = fs::read_to_string(Paths::roblox_client_settings_file()).unwrap();
        serde_json::from_str(&FastFlagManager::strip_json_comments(&content)).unwrap()
    };

    let _ = run_frame(&ctx, &mut win, size, vec![], egui::Modifiers::NONE);

    // Drop .json file onto FastFlags tab -> opens Import Diff Preview modal
    let drop_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
        dropped_files: vec![egui::DroppedFile {
            path: Some(import_path.clone()),
            ..Default::default()
        }],
        ..Default::default()
    };
    let _drop_out = ctx.run(drop_input, |ctx| win.update_ui(ctx));
    // Frame 1 after opening a new egui::Window is egui's invisible sizing pass; next frame paints it.
    let _sizing_out = run_frame(&ctx, &mut win, size, vec![], egui::Modifiers::NONE);
    let modal_out = run_frame(&ctx, &mut win, size, vec![], egui::Modifiers::NONE);
    let modal_txt = joined_text(&modal_out);
    assert!(
        modal_txt.contains("FastFlags Import Diff Preview"),
        "Import diff modal did not appear; modal_out:\n{}",
        modal_txt
    );
    assert!(modal_txt.contains("+1 Added"));
    assert!(modal_txt.contains("~1 Modified"));
    assert!(modal_txt.contains("-0 Removed"));
    assert!(modal_txt.contains("FFlagDebugSkyGray"));
    assert!(modal_txt.contains("DFIntTaskSchedulerTargetFps"));

    // Cancel leaves editor & disk untouched (next frame no longer shows modal)
    let _cancel_click = click_text_matching(&ctx, &mut win, size, &modal_out, "Cancel");
    let cancel_out = run_frame(&ctx, &mut win, size, vec![], egui::Modifiers::NONE);
    assert!(!joined_text(&cancel_out).contains("FastFlags Import Diff Preview"));
    let disk_after_cancel = read_player_disk();
    assert_eq!(disk_after_cancel["DFIntTaskSchedulerTargetFps"], json!(240));
    assert!(disk_after_cancel.get("FFlagDebugSkyGray").is_none());

    // Drop again -> Esc closes cleanly without mutating
    let drop_input_esc = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
        dropped_files: vec![egui::DroppedFile {
            path: Some(import_path.clone()),
            ..Default::default()
        }],
        ..Default::default()
    };
    let _ = ctx.run(drop_input_esc, |ctx| win.update_ui(ctx));
    let _ = run_frame(&ctx, &mut win, size, vec![], egui::Modifiers::NONE);
    let esc_out = send_key(&ctx, &mut win, size, egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!joined_text(&esc_out).contains("FastFlags Import Diff Preview"));
    assert!(read_player_disk().get("FFlagDebugSkyGray").is_none());

    // Drop again and Confirm Merge -> applies merge and pushes Undo snapshot
    let drop_input2 = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
        dropped_files: vec![egui::DroppedFile {
            path: Some(import_path),
            ..Default::default()
        }],
        ..Default::default()
    };
    let _ = ctx.run(drop_input2, |ctx| win.update_ui(ctx));
    let _ = run_frame(&ctx, &mut win, size, vec![], egui::Modifiers::NONE);
    let modal_out2 = run_frame(&ctx, &mut win, size, vec![], egui::Modifiers::NONE);
    let _confirmed_out = click_text_matching(&ctx, &mut win, size, &modal_out2, "Confirm Merge");
    let disk_after_confirm = read_player_disk();
    assert_eq!(disk_after_confirm["DFIntTaskSchedulerTargetFps"], json!(360));
    assert_eq!(disk_after_confirm["FFlagDebugSkyGray"], json!("True"));

    // Ctrl+Z undoes the confirmed import merge
    let _ = send_key(&ctx, &mut win, size, egui::Key::Z, ctrl);
    let disk_after_undo = read_player_disk();
    assert_eq!(disk_after_undo["DFIntTaskSchedulerTargetFps"], json!(240));
    assert!(disk_after_undo.get("FFlagDebugSkyGray").is_none());
}

#[test]
fn test_m3_item14_headless_studio_player_sync_diff_and_persistence() {
    let _sb = LocalAppDataSandbox::new("item14_sync_diff");
    let mut cfg = AppConfig::default();
    cfg.startup_tab = StartupTab::FastFlags;
    cfg.autosave_enabled = true;
    cfg.save().unwrap();

    FastFlagManager::save_from_json(
        r#"{
            "DFIntTaskSchedulerTargetFps": 240,
            "FFlagDisablePostFx": "True",
            "FFlagDebugGraphicsDisableDirect3D11": "True",
            "FFlagHandleAltEnterFullscreenManually": "False",
            "FFlagEnableInGameMenuChrome": "False"
        }"#,
        &mut cfg,
        None,
    )
    .unwrap();

    FastFlagManager::save_studio_from_json(
        r#"{
            "DFIntTaskSchedulerTargetFps": 120,
            "FFlagDebugSkyGray": "True",
            "FFlagStudioRibbonBarV2": "True"
        }"#,
        &mut cfg,
        None,
    )
    .unwrap();

    let ctx = egui::Context::default();
    StyleManager::setup_fonts(&ctx);
    let mut win = MainWindow::new();
    let size = egui::vec2(1000.0, 2600.0);

    let out0 = run_frame(&ctx, &mut win, size, vec![], egui::Modifiers::NONE);
    let sync_out = click_text_matching(&ctx, &mut win, size, &out0, "Studio <-> Player Sync & Diff");
    let sync_txt = joined_text(&sync_out);

    assert!(sync_txt.contains("Studio <-> Player FastFlag Sync & Diff"));
    assert!(sync_txt.contains("Different"));
    assert!(sync_txt.contains("Only in Player"));
    assert!(sync_txt.contains("Only in Studio"));
    assert!(sync_txt.contains("[Excluded->Studio]"));
    assert!(sync_txt.contains("[Excluded->Player]"));
    assert!(sync_txt.contains("Copy All Compatible Player -> Studio"));
    assert!(sync_txt.contains("Copy All Compatible Studio -> Player"));

    // 1. Copy All Compatible Player -> Studio
    let after_p2s_out = click_text_matching(
        &ctx,
        &mut win,
        size,
        &sync_out,
        "Copy All Compatible Player -> Studio",
    );
    let studio_disk_raw = fs::read_to_string(Paths::studio_flags_file()).unwrap();
    let studio_disk: Value =
        serde_json::from_str(&FastFlagManager::strip_json_comments(&studio_disk_raw)).unwrap();
    assert_eq!(studio_disk["DFIntTaskSchedulerTargetFps"], json!(240));
    assert_eq!(studio_disk["FFlagDisablePostFx"], json!("True"));
    assert!(studio_disk.get("FFlagDebugGraphicsDisableDirect3D11").is_none());
    assert!(studio_disk.get("FFlagHandleAltEnterFullscreenManually").is_none());
    assert!(studio_disk.get("FFlagEnableInGameMenuChrome").is_none());

    let cfg_after_p2s = AppConfig::load();
    assert_eq!(
        cfg_after_p2s.studio_custom_flags.get("FFlagDisablePostFx"),
        Some(&json!("True"))
    );
    assert!(!cfg_after_p2s
        .studio_custom_flags
        .contains_key("FFlagDebugGraphicsDisableDirect3D11"));

    // 2. Copy All Compatible Studio -> Player
    let _after_s2p_out = click_text_matching(
        &ctx,
        &mut win,
        size,
        &after_p2s_out,
        "Copy All Compatible Studio -> Player",
    );
    let cfg_after_s2p = AppConfig::load();
    let player_disk_path =
        FastFlagManager::resolve_client_app_settings_path_for_config(Some(&cfg_after_s2p), None)
            .unwrap();
    assert_eq!(player_disk_path, Paths::oxidestrap_mods_client_settings_file());
    let player_disk_raw = fs::read_to_string(&player_disk_path).unwrap();
    let player_disk: Value =
        serde_json::from_str(&FastFlagManager::strip_json_comments(&player_disk_raw)).unwrap();
    assert_eq!(player_disk["FFlagDebugSkyGray"], json!("True"));
    assert!(player_disk.get("FFlagStudioRibbonBarV2").is_none());
    // Existing Player-only flag preserved
    assert_eq!(player_disk["FFlagEnableInGameMenuChrome"], json!("False"));

    assert_eq!(
        cfg_after_s2p.custom_flags.get("FFlagDebugSkyGray"),
        Some(&json!("True"))
    );
    assert!(!cfg_after_s2p
        .custom_flags
        .contains_key("FFlagStudioRibbonBarV2"));

    // Verify FlagSyncDiffStatus import/coverage sanity
    let _s = FlagSyncDiffStatus::Different;
}
