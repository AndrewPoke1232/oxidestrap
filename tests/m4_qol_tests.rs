//! OxideStrap Milestone M4 Integration Tests (Items 15–17)
//!
//! All tests run in isolated RAII sandboxes (`LocalAppDataSandbox` + `set_test_safety_guard(true)`)
//! and never touch live `%LocalAppData%\OxideStrap`, `%LocalAppData%\Roblox`,
//! `RobloxPlayerBeta.exe`, or `RobloxStudioBeta.exe`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

use eframe::egui;
use serde_json::Value;

use oxidestrap::config::{AppConfig, Paths, SoundTheme};
use oxidestrap::launcher::process::{acquire_process_test_lock, set_test_safety_guard};
use oxidestrap::mods::asset_manager::AssetModManager;
use oxidestrap::mods::audio_preview::{
    load_and_validate_audio_bytes, resolve_sound_preview_source, AudioPreviewPlayer,
};
use oxidestrap::ui::app::MainWindow;
use oxidestrap::ui::style::StyleManager;

static M4_SEQ: AtomicUsize = AtomicUsize::new(1);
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
        let id = M4_SEQ.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "oxidestrap_m4_qol_{}_{}_{}",
            tag,
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("OxideStrap").join("mods").join("packs")).unwrap();
        fs::create_dir_all(root.join("Roblox").join("Versions")).unwrap();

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

    fn fake_player_version(&self, name: &str) -> PathBuf {
        let dir = self.root.join("Roblox").join("Versions").join(name);
        fs::create_dir_all(dir.join("content").join("textures")).unwrap();
        fs::create_dir_all(dir.join("content").join("sounds")).unwrap();
        dir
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
        egui::vec2(1000.0, 2600.0),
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

fn send_key(ctx: &egui::Context, win: &mut MainWindow, key: egui::Key, modifiers: egui::Modifiers) -> egui::FullOutput {
    let screen = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(1000.0, 2600.0),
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

fn build_pcm_wav_bytes(sample_rate: u32, channels: u16, num_samples: usize) -> Vec<u8> {
    let bits_per_sample: u16 = 16;
    let block_align = channels * (bits_per_sample / 8);
    let byte_rate = sample_rate * block_align as u32;
    let data_size = (num_samples * block_align as usize) as u32;
    let riff_size = 36 + data_size;

    let mut out = Vec::with_capacity(44 + data_size as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits_per_sample.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_size.to_le_bytes());
    for i in 0..(num_samples * channels as usize) {
        out.extend_from_slice(&((i as i16).wrapping_mul(100)).to_le_bytes());
    }
    out
}

fn write_zip_entries(zip_path: &Path, entries: &[(&str, &[u8])]) {
    let file = fs::File::create(zip_path).unwrap();
    let mut writer = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    for (name, data) in entries {
        writer.start_file(*name, opts).unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap();
}

#[test]
fn test_m4_item15_audio_preview_presets_custom_errors_and_ui() {
    let sb = LocalAppDataSandbox::new("item15");

    for (theme, ch, rate) in [
        (SoundTheme::Default, 2u16, 48_000u32),
        (SoundTheme::ClassicOof, 1u16, 22_050u32),
        (SoundTheme::Minecraft, 1u16, 44_100u32),
    ] {
        let mut cfg = AppConfig::default();
        cfg.sound_theme = theme;
        let src = resolve_sound_preview_source(&cfg).unwrap();
        let (bytes, info) = load_and_validate_audio_bytes(&src).unwrap();
        assert!(!bytes.is_empty());
        assert_eq!((info.channels, info.sample_rate), (ch, rate));
    }

    // Custom WAV & OGG
    let wav_path = sb.root.join("custom_test.wav");
    fs::write(&wav_path, build_pcm_wav_bytes(44_100, 1, 220)).unwrap();
    let mut cfg = AppConfig::default();
    cfg.sound_theme = SoundTheme::Custom;
    cfg.custom_sound_path = Some(wav_path.to_string_lossy().to_string());
    let src = resolve_sound_preview_source(&cfg).unwrap();
    let (_, info) = load_and_validate_audio_bytes(&src).unwrap();
    assert_eq!((info.channels, info.sample_rate), (1, 44_100));

    // Error paths on player
    let player = AudioPreviewPlayer::default();
    assert!(!player.is_playing());
    let mut empty_cfg = AppConfig::default();
    empty_cfg.sound_theme = SoundTheme::Custom;
    empty_cfg.custom_sound_path = None;
    assert!(player.play_config(&empty_cfg, None).is_err());
    assert!(player.status_snapshot().last_error.is_some());
    player.stop();
    assert!(!player.is_playing());

    // Headless Mods tab -> Fonts & Sounds sub-tab renders Play Test Audio button
    let ctx = egui::Context::default();
    StyleManager::setup_fonts(&ctx);
    let mut win = MainWindow::new();
    let out_tab = send_key(&ctx, &mut win, egui::Key::Num4, ctrl_mods());
    let out = click_text(&ctx, &mut win, &out_tab, "[Fonts & Sounds]");
    let text = extract_texts(&out);
    assert!(text.contains("Play Test Audio"), "Mods Fonts & Sounds sub-tab missing Play Test Audio:\n{}", text);
}

#[test]
fn test_m4_item16_mod_pack_priority_order_conflict_winner_and_safe_mode() {
    let sb = LocalAppDataSandbox::new("item16");

    // Legacy config without mod_pack_order deserializes cleanly
    let legacy: AppConfig = serde_json::from_str(r#"{"target_fps":120}"#).unwrap();
    assert!(legacy.mod_pack_order.is_empty());
    let serialized: Value = serde_json::to_value(&AppConfig::default()).unwrap();
    assert!(serialized.get("mod_pack_order").is_some());

    // Two conflicting packs
    let packs_dir = Paths::mod_packs_dir();
    fs::create_dir_all(packs_dir.join("BasePack/content/textures")).unwrap();
    fs::create_dir_all(packs_dir.join("TopPack/content/textures")).unwrap();
    fs::write(packs_dir.join("BasePack/content/textures/sky.png"), b"BASE_SKY").unwrap();
    fs::write(packs_dir.join("BasePack/content/textures/base_only.png"), b"BASE_ONLY").unwrap();
    fs::write(packs_dir.join("TopPack/content/textures/sky.png"), b"TOP_SKY").unwrap();
    fs::write(packs_dir.join("TopPack/content/textures/top_only.png"), b"TOP_ONLY").unwrap();

    let mut cfg = AppConfig::default();
    cfg.mod_pack_order = vec!["TopPack".into(), "BasePack".into()];
    cfg.save().unwrap();

    let loaded = AppConfig::load();
    assert_eq!(loaded.mod_pack_order, vec!["TopPack", "BasePack"]);

    let (packs, conflicts) = AssetModManager::scan_mod_packs(&loaded);
    assert_eq!(packs.len(), 2);
    assert_eq!(packs[0].name, "TopPack");
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].winner(), Some("TopPack"));

    let ver_dir = sb.fake_player_version("version-m4-item16");
    let sky_dst = ver_dir.join("content/textures/sky.png");
    fs::write(&sky_dst, b"VANILLA_SKY").unwrap();

    AssetModManager::apply_mods(&ver_dir, &loaded).unwrap();
    assert_eq!(fs::read(&sky_dst).unwrap(), b"TOP_SKY");
    assert_eq!(
        fs::read(ver_dir.join("content/textures/base_only.png")).unwrap(),
        b"BASE_ONLY"
    );
    assert_eq!(
        fs::read(ver_dir.join("content/textures/top_only.png")).unwrap(),
        b"TOP_ONLY"
    );

    // Move BasePack up to #1 -> BasePack overwrites TopPack
    let mut flipped = loaded.clone();
    assert!(AssetModManager::move_mod_pack(&mut flipped, "BasePack", -1));
    assert_eq!(flipped.mod_pack_order, vec!["BasePack", "TopPack"]);
    AssetModManager::apply_mods(&ver_dir, &flipped).unwrap();
    assert_eq!(fs::read(&sky_dst).unwrap(), b"BASE_SKY");

    // Safe Mode restores vanilla
    AssetModManager::strip_mods_for_safe_mode(&ver_dir).unwrap();
    assert_eq!(fs::read(&sky_dst).unwrap(), b"VANILLA_SKY");
    assert!(!ver_dir.join("content/textures/top_only.png").exists());

    // Headless UI -> Mod Packs sub-tab renders Move Up / Move Down & Conflict Winner
    let ctx = egui::Context::default();
    StyleManager::setup_fonts(&ctx);
    let mut win = MainWindow::new();
    let out_tab = send_key(&ctx, &mut win, egui::Key::Num4, ctrl_mods());
    let out = click_text(&ctx, &mut win, &out_tab, "[Mod Packs]");
    let text = extract_texts(&out);
    assert!(text.contains("Move Up"), "Missing Move Up:\n{}", text);
    assert!(text.contains("Move Down"), "Missing Move Down:\n{}", text);
    assert!(
        text.contains("Conflict Winner: TopPack (overrides BasePack)"),
        "Missing Conflict Winner:\n{}",
        text
    );
}

#[test]
fn test_m4_item17_zip_importer_security_and_mods_tab_drag_drop() {
    let sb = LocalAppDataSandbox::new("item17");
    let packs_dir = Paths::mod_packs_dir();

    // 1. Reject Zip-Slip & binary payload without leaving partial directories
    let evil_zip = sb.root.join("evil.zip");
    write_zip_entries(
        &evil_zip,
        &[
            ("../../escape.txt", b"BAD"),
            ("content/textures/ok.png", b"OK"),
        ],
    );
    assert!(AssetModManager::import_mod_pack_from_zip(&evil_zip).is_err());
    assert!(fs::read_dir(&packs_dir).unwrap().next().is_none());

    // 2. Valid wrapped .zip + folder + loose .ogg dropped onto Mods tab
    let good_zip = sb.root.join("SkyMod.zip");
    write_zip_entries(
        &good_zip,
        &[("SkyModWrapper/content/textures/sky.png", b"SKY_BYTES")],
    );

    let drop_folder = sb.root.join("HudFolder");
    fs::create_dir_all(drop_folder.join("textures")).unwrap();
    fs::write(drop_folder.join("textures/hud.png"), b"HUD_BYTES").unwrap();

    let drop_ogg = sb.root.join("boom.ogg");
    fs::write(&drop_ogg, AssetModManager::SOUND_CLASSIC_OOF).unwrap();

    let ctx = egui::Context::default();
    StyleManager::setup_fonts(&ctx);
    let mut win = MainWindow::new();
    let out_tab = send_key(&ctx, &mut win, egui::Key::Num4, ctrl_mods());
    let out_packs = click_text(&ctx, &mut win, &out_tab, "[Mod Packs]");
    let tab_text = extract_texts(&out_packs);
    assert!(tab_text.contains("Import .zip Pack..."), "Missing Import .zip Pack:\n{}", tab_text);

    let mut drop_raw = egui::RawInput::default();
    drop_raw.screen_rect = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(1000.0, 2600.0),
    ));
    drop_raw.dropped_files = vec![
        egui::DroppedFile {
            path: Some(good_zip),
            ..Default::default()
        },
        egui::DroppedFile {
            path: Some(drop_folder),
            ..Default::default()
        },
        egui::DroppedFile {
            path: Some(drop_ogg),
            ..Default::default()
        },
    ];
    let _ = ctx.run(drop_raw, |ctx| win.update_ui(ctx));

    assert!(packs_dir.join("SkyMod/content/textures/sky.png").is_file());
    assert!(packs_dir.join("HudFolder/content/textures/hud.png").is_file());
    assert!(packs_dir.join("boom/content/sounds/boom.ogg").is_file());

    // Persisted in config.json via autosave
    let persisted: Value =
        serde_json::from_str(&fs::read_to_string(Paths::config_file()).unwrap()).unwrap();
    let order = persisted["mod_pack_order"].as_array().unwrap();
    let names: Vec<&str> = order.iter().filter_map(|v| v.as_str()).collect();
    assert!(names.contains(&"SkyMod"));
    assert!(names.contains(&"HudFolder"));
    assert!(names.contains(&"boom"));
}

#[test]
fn test_m4_item16_readonly_source_files_safe_mode_preserves_vanilla() {
    let sb = LocalAppDataSandbox::new("item16_readonly");
    let packs_dir = Paths::mod_packs_dir();
    let pack_tex = packs_dir.join("ReadOnlyPack/content/textures");
    fs::create_dir_all(&pack_tex).unwrap();

    let src_sky = pack_tex.join("sky.png");
    let src_added = pack_tex.join("added_ro.png");
    fs::write(&src_sky, b"RO_PACK_SKY").unwrap();
    fs::write(&src_added, b"RO_PACK_ADDED").unwrap();
    for p in [&src_sky, &src_added] {
        let mut perms = fs::metadata(p).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(p, perms).unwrap();
    }

    let ver_dir = sb.fake_player_version("version-m4-readonly");
    let dst_sky = ver_dir.join("content/textures/sky.png");
    let dst_added = ver_dir.join("content/textures/added_ro.png");
    fs::write(&dst_sky, b"VANILLA_SKY").unwrap();

    AssetModManager::apply_mods(&ver_dir, &AppConfig::default()).unwrap();
    assert_eq!(fs::read(&dst_sky).unwrap(), b"RO_PACK_SKY");
    assert_eq!(fs::read(&dst_added).unwrap(), b"RO_PACK_ADDED");
    assert!(!fs::metadata(&dst_sky).unwrap().permissions().readonly());
    assert!(!fs::metadata(&dst_added).unwrap().permissions().readonly());

    AssetModManager::strip_mods_for_safe_mode(&ver_dir).unwrap();
    assert!(dst_sky.is_file(), "vanilla sky.png must exist after Safe Mode");
    assert_eq!(fs::read(&dst_sky).unwrap(), b"VANILLA_SKY");
    assert!(!dst_added.exists(), "added readonly mod file must be removed");

    for p in [&src_sky, &src_added] {
        if let Ok(m) = fs::metadata(p) {
            let mut perms = m.permissions();
            perms.set_readonly(false);
            let _ = fs::set_permissions(p, perms);
        }
    }
}

#[test]
fn test_m4_item16_missing_backup_and_backup_failure_safety() {
    let sb = LocalAppDataSandbox::new("item16_backup_safety");
    let packs_dir = Paths::mod_packs_dir();
    let pack_tex = packs_dir.join("FailPack/content/textures");
    fs::create_dir_all(&pack_tex).unwrap();
    fs::write(pack_tex.join("sky.png"), b"MOD_SKY").unwrap();

    // 1. Missing backup file in .oxidestrap_vanilla_backup/ must fail Safe Mode and preserve state
    let ver_a = sb.fake_player_version("version-m4-missing-backup");
    let dst_sky_a = ver_a.join("content/textures/sky.png");
    fs::write(&dst_sky_a, b"VANILLA_SKY_B").unwrap();

    AssetModManager::apply_mods(&ver_a, &AppConfig::default()).unwrap();
    assert_eq!(fs::read(&dst_sky_a).unwrap(), b"MOD_SKY");

    let backup_dir_a = ver_a.join(".oxidestrap_vanilla_backup");
    let manifest_a = ver_a.join(".oxidestrap_mod_manifest.json");
    fs::remove_file(backup_dir_a.join("textures/sky.png")).unwrap();

    let safe_res = AssetModManager::strip_mods_for_safe_mode(&ver_a);
    assert!(safe_res.is_err(), "strip_mods_for_safe_mode must return Err when backup file is missing");
    assert_eq!(safe_res.unwrap_err().kind(), std::io::ErrorKind::NotFound);
    assert!(backup_dir_a.is_dir(), ".oxidestrap_vanilla_backup must be preserved");
    assert!(manifest_a.is_file(), ".oxidestrap_mod_manifest.json must be preserved");
    assert!(dst_sky_a.is_file(), "sky.png must NOT be deleted when backup is missing");

    // 2. Blocking regular file preventing backup creation in apply_mods must return Err without overwriting
    let ver_b = sb.fake_player_version("version-m4-blocked-backup");
    let dst_sky_b = ver_b.join("content/textures/sky.png");
    fs::write(&dst_sky_b, b"VANILLA_SKY_C").unwrap();
    let backup_dir_b = ver_b.join(".oxidestrap_vanilla_backup");
    fs::create_dir_all(&backup_dir_b).unwrap();
    fs::write(backup_dir_b.join("textures"), b"BLOCKER").unwrap();

    let apply_res = AssetModManager::apply_mods(&ver_b, &AppConfig::default());
    assert!(apply_res.is_err(), "apply_mods must propagate backup creation error");
    assert_eq!(
        fs::read(&dst_sky_b).unwrap(),
        b"VANILLA_SKY_C",
        "vanilla sky.png must not be overwritten unbacked-up"
    );
    assert!(
        !ver_b.join(".oxidestrap_mod_manifest.json").exists(),
        "manifest must not record an unbacked-up overwrite"
    );
}
