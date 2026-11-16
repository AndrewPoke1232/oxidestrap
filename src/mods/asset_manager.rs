use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use crate::config::{AppConfig, CursorTheme, FontTheme, Paths};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModPackInfo {
    pub name: String,
    pub path: PathBuf,
    pub enabled: bool,
    pub file_count: usize,
    pub total_bytes: u64,
    pub rel_paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModConflict {
    pub rel_path: String,
    pub packs: Vec<String>,
}

pub struct AssetModManager;

impl AssetModManager {
    /// Target font filenames in Roblox client content/fonts directory that define the core UI typography
    pub const TARGET_FONT_FILES: &'static [&'static str] = &[
        "BuilderSans-Regular.otf",
        "BuilderSans-Medium.otf",
        "BuilderSans-Bold.otf",
        "BuilderSans-ExtraBold.otf",
        "SourceSansPro-Regular.ttf",
        "SourceSansPro-Bold.ttf",
        "SourceSansPro-It.ttf",
        "SourceSansPro-Light.ttf",
        "SourceSansPro-Semibold.ttf",
    ];

    /// Resolves the filesystem path to the selected font theme
    pub fn resolve_font_source(config: &AppConfig) -> Option<PathBuf> {
        match config.font_theme {
            FontTheme::Default => None,
            FontTheme::ComicSans => {
                let p = PathBuf::from(r"C:\Windows\Fonts\comic.ttf");
                if p.exists() { Some(p) } else { None }
            }
            FontTheme::SegoeUI => {
                let p = PathBuf::from(r"C:\Windows\Fonts\segoeui.ttf");
                if p.exists() { Some(p) } else { None }
            }
            FontTheme::Consolas => {
                let p = PathBuf::from(r"C:\Windows\Fonts\consola.ttf");
                if p.exists() { Some(p) } else { None }
            }
            FontTheme::Arial => {
                let p = PathBuf::from(r"C:\Windows\Fonts\arial.ttf");
                if p.exists() { Some(p) } else { None }
            }
            FontTheme::Impact => {
                let p = PathBuf::from(r"C:\Windows\Fonts\impact.ttf");
                if p.exists() { Some(p) } else { None }
            }
            FontTheme::TrebuchetMS => {
                let p = PathBuf::from(r"C:\Windows\Fonts\trebuc.ttf");
                if p.exists() { Some(p) } else { None }
            }
            FontTheme::Tahoma => {
                let p = PathBuf::from(r"C:\Windows\Fonts\tahoma.ttf");
                if p.exists() { Some(p) } else { None }
            }
            FontTheme::Verdana => {
                let p = PathBuf::from(r"C:\Windows\Fonts\verdana.ttf");
                if p.exists() { Some(p) } else { None }
            }
            FontTheme::Minecraft => {
                let font_dir = Paths::oxidestrap_dir().join("fonts");
                let font_path = font_dir.join("Minecraft.otf");
                if !font_path.exists() {
                    let _ = fs::create_dir_all(&font_dir);
                    let _ = fs::write(&font_path, include_bytes!("../assets/Minecraft.otf"));
                }
                Some(font_path)
            }
            FontTheme::Custom => {
                if let Some(ref path_str) = config.custom_font_path {
                    let p = PathBuf::from(path_str);
                    if p.exists() && p.is_file() {
                        Some(p)
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
        }
    }

    /// Applies or restores the custom font theme in the Roblox version directory
    pub fn apply_font_theme(version_dir: &Path, config: &AppConfig) -> std::io::Result<()> {
        let fonts_dir = version_dir.join("content").join("fonts");
        if !fonts_dir.exists() {
            return Ok(());
        }

        let backup_dir = fonts_dir.join(".vanilla_backup");
        let families_dir = fonts_dir.join("families");

        if config.font_theme == FontTheme::Default {
            // Restore vanilla fonts if backup exists
            if backup_dir.exists() {
                let copy_if_changed = |src: &Path, dst: &Path| {
                    if let Ok(src_bytes) = fs::read(src) {
                        let same = fs::metadata(dst).ok().map(|m| m.len()) == Some(src_bytes.len() as u64)
                            && fs::read(dst).ok().as_deref() == Some(src_bytes.as_slice());
                        if !same {
                            let _ = fs::write(dst, &src_bytes);
                        }
                    }
                };
                for file_name in Self::TARGET_FONT_FILES {
                    let backup_file = backup_dir.join(file_name);
                    if backup_file.exists() {
                        copy_if_changed(&backup_file, &fonts_dir.join(file_name));
                    }
                }
                let backup_families = backup_dir.join("families");
                if backup_families.exists() {
                    let bs_backup = backup_families.join("BuilderSans.json");
                    if bs_backup.exists() {
                        copy_if_changed(&bs_backup, &families_dir.join("BuilderSans.json"));
                    }
                    let ssp_backup = backup_families.join("SourceSansPro.json");
                    if ssp_backup.exists() {
                        copy_if_changed(&ssp_backup, &families_dir.join("SourceSansPro.json"));
                    }
                }
                let _ = fs::remove_dir_all(&backup_dir);
            }
            return Ok(());
        }

        if let Some(font_source) = Self::resolve_font_source(config) {
            // 1. Create vanilla backup before first modification if not already backed up
            if !backup_dir.exists() {
                let _ = fs::create_dir_all(&backup_dir);
                let backup_families = backup_dir.join("families");
                let _ = fs::create_dir_all(&backup_families);

                for file_name in Self::TARGET_FONT_FILES {
                    let src_file = fonts_dir.join(file_name);
                    if src_file.exists() {
                        let _ = fs::copy(&src_file, backup_dir.join(file_name));
                    }
                }
                if families_dir.exists() {
                    let bs_json = families_dir.join("BuilderSans.json");
                    if bs_json.exists() {
                        let _ = fs::copy(&bs_json, backup_families.join("BuilderSans.json"));
                    }
                    let ssp_json = families_dir.join("SourceSansPro.json");
                    if ssp_json.exists() {
                        let _ = fs::copy(&ssp_json, backup_families.join("SourceSansPro.json"));
                    }
                }
            }

            // 2. Overwrite target font files only when length/bytes differ (eliminates 9x Defender-scanned writes on hot launches)
            if let Ok(font_bytes) = fs::read(&font_source) {
                let expected_len = font_bytes.len() as u64;
                for file_name in Self::TARGET_FONT_FILES {
                    let dst_path = fonts_dir.join(file_name);
                    let already_matches = fs::metadata(&dst_path).ok().map(|m| m.len()) == Some(expected_len)
                        && fs::read(&dst_path).ok().as_deref() == Some(font_bytes.as_slice());
                    if !already_matches {
                        let _ = fs::write(&dst_path, &font_bytes);
                    }
                }
            } else {
                for file_name in Self::TARGET_FONT_FILES {
                    let dst_path = fonts_dir.join(file_name);
                    let _ = fs::copy(&font_source, dst_path);
                }
            }

            // 3. Update family manifests in content/fonts/families only if content changed
            if families_dir.exists() {
                let builder_sans_manifest = serde_json::json!({
                    "name": "Builder Sans",
                    "faces": [
                        { "name": "Regular", "weight": 400, "style": "normal", "assetId": "rbxasset://fonts/BuilderSans-Regular.otf" },
                        { "name": "Medium", "weight": 500, "style": "normal", "assetId": "rbxasset://fonts/BuilderSans-Medium.otf" },
                        { "name": "Bold", "weight": 700, "style": "normal", "assetId": "rbxasset://fonts/BuilderSans-Bold.otf" },
                        { "name": "Extra Bold", "weight": 800, "style": "normal", "assetId": "rbxasset://fonts/BuilderSans-ExtraBold.otf" }
                    ]
                });
                let source_sans_manifest = serde_json::json!({
                    "name": "Source Sans Pro",
                    "faces": [
                        { "name": "Light", "weight": 300, "style": "normal", "assetId": "rbxasset://fonts/SourceSansPro-Light.ttf" },
                        { "name": "Regular", "weight": 400, "style": "normal", "assetId": "rbxasset://fonts/SourceSansPro-Regular.ttf" },
                        { "name": "Italic", "weight": 400, "style": "italic", "assetId": "rbxasset://fonts/SourceSansPro-It.ttf" },
                        { "name": "Semi Bold", "weight": 600, "style": "normal", "assetId": "rbxasset://fonts/SourceSansPro-Semibold.ttf" },
                        { "name": "Bold", "weight": 700, "style": "normal", "assetId": "rbxasset://fonts/SourceSansPro-Bold.ttf" }
                    ]
                });
                if let Ok(serialized) = serde_json::to_string_pretty(&builder_sans_manifest) {
                    let bs_target = families_dir.join("BuilderSans.json");
                    if fs::read_to_string(&bs_target).ok().as_deref() != Some(serialized.as_str()) {
                        let _ = fs::write(bs_target, serialized);
                    }
                }
                if let Ok(serialized) = serde_json::to_string_pretty(&source_sans_manifest) {
                    let ssp_target = families_dir.join("SourceSansPro.json");
                    if fs::read_to_string(&ssp_target).ok().as_deref() != Some(serialized.as_str()) {
                        let _ = fs::write(ssp_target, serialized);
                    }
                }
            }
        }

        Ok(())
    }

    /// Applies font theme to all installed Roblox versions immediately
    pub fn apply_font_theme_to_installed(config: &AppConfig) -> std::io::Result<()> {
        let dirs = crate::launcher::updater::RobloxUpdater::get_all_installed_version_dirs();
        if dirs.is_empty() {
            if let Some((_, version_dir)) = crate::launcher::updater::RobloxUpdater::get_installed_version_fast() {
                Self::apply_font_theme(&version_dir, config)?;
            }
        } else {
            let mut last_err = None;
            let mut any_ok = false;
            for version_dir in dirs {
                match Self::apply_font_theme(&version_dir, config) {
                    Ok(()) => any_ok = true,
                    Err(e) => last_err = Some(e),
                }
            }
            if !any_ok {
                if let Some(e) = last_err {
                    return Err(e);
                }
            }
        }
        Ok(())
    }

    /// Embedded sound assets for death sound customization
    pub const SOUND_CLASSIC_OOF: &'static [u8] = crate::assets::SOUND_CLASSIC_OOF;
    pub const SOUND_MINECRAFT_HURT: &'static [u8] = crate::assets::SOUND_MINECRAFT_HURT;
    #[allow(dead_code)]
    pub const SOUND_MINECRAFT_DAMAGE: &'static [u8] = crate::assets::SOUND_MINECRAFT_DAMAGE;
    pub const SOUND_DEFAULT_PUFF: &'static [u8] = crate::assets::SOUND_DEFAULT_PUFF;

    /// Checks if a file is a corrupt dummy placeholder (e.g. sound files < 1000 bytes or matching placeholder signature)
    pub fn is_corrupt_placeholder(path: &Path) -> bool {
        let name = path.file_name().and_then(|f| f.to_str()).unwrap_or("");
        let is_sound = name.eq_ignore_ascii_case("ouch.ogg")
            || name.eq_ignore_ascii_case("oof.ogg")
            || name.eq_ignore_ascii_case("ouch.mp3");

        if let Ok(meta) = fs::metadata(path) {
            if meta.is_file() {
                if is_sound && meta.len() < 1000 {
                    return true;
                }
                if let Ok(mut f) = fs::File::open(path) {
                    use std::io::Read;
                    let mut buf = [0u8; 64];
                    if let Ok(n) = f.read(&mut buf) {
                        if n >= 15 && buf[..n].windows(11).any(|w| w == b"Placeholder") {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    /// Purges known dummy / corrupted sound placeholders from the user's mods directory
    pub fn clean_corrupt_placeholders() {
        let mods_sounds = Paths::mods_dir().join("content").join("sounds");
        if mods_sounds.exists() {
            let ouch_mod = mods_sounds.join("ouch.ogg");
            if Self::is_corrupt_placeholder(&ouch_mod) {
                let _ = fs::remove_file(&ouch_mod);
            }
            let oof_mod = mods_sounds.join("oof.ogg");
            if Self::is_corrupt_placeholder(&oof_mod) {
                let _ = fs::remove_file(&oof_mod);
            }
        }
    }

    /// Applies or restores the custom sound theme in the Roblox version directory
    pub fn apply_sound_theme(version_dir: &Path, config: &AppConfig) -> std::io::Result<()> {
        let sounds_dir = version_dir.join("content").join("sounds");
        if !sounds_dir.exists() {
            let _ = fs::create_dir_all(&sounds_dir);
        }

        let ouch_target = sounds_dir.join("ouch.ogg");
        let oof_target = sounds_dir.join("oof.ogg");
        let ouch_mp3 = sounds_dir.join("ouch.mp3");
        let death_ogg = sounds_dir.join("death.ogg");

        let backup_dir = sounds_dir.join(".vanilla_backup");
        let backup_ouch = backup_dir.join("ouch.ogg");
        let backup_oof = backup_dir.join("oof.ogg");
        let backup_ouch_mp3 = backup_dir.join("ouch.mp3");

        // Helper to safely write bytes only when target length or content differs (eliminates redundant disk writes/AV scans)
        let safe_write = |path: &Path, data: &[u8]| -> std::io::Result<()> {
            if let Ok(meta) = fs::metadata(path) {
                if meta.len() == data.len() as u64
                    && fs::read(path).ok().as_deref() == Some(data)
                {
                    return Ok(());
                }
                if meta.permissions().readonly() {
                    let mut perms = meta.permissions();
                    perms.set_readonly(false);
                    let _ = fs::set_permissions(path, perms);
                }
            }
            match fs::write(path, data) {
                Ok(()) => Ok(()),
                Err(_) => {
                    // Fallback for Windows sharing violation when Roblox has the sound file mapped:
                    // rename existing file aside, write the new file, and remove the old file if possible.
                    let old_tmp = path.with_extension("ogg.old");
                    let _ = fs::remove_file(&old_tmp);
                    let _ = fs::rename(path, &old_tmp);
                    let res = fs::write(path, data);
                    let _ = fs::remove_file(&old_tmp);
                    res
                }
            }
        };

        // Helper to safely copy a file only when target length or content differs
        let safe_copy = |src: &Path, dst: &Path| -> std::io::Result<()> {
            if let (Ok(src_meta), Ok(dst_meta)) = (fs::metadata(src), fs::metadata(dst)) {
                if src_meta.len() == dst_meta.len() {
                    if let (Ok(sb), Ok(db)) = (fs::read(src), fs::read(dst)) {
                        if sb == db {
                            return Ok(());
                        }
                    }
                }
                if dst_meta.permissions().readonly() {
                    let mut perms = dst_meta.permissions();
                    perms.set_readonly(false);
                    let _ = fs::set_permissions(dst, perms);
                }
            } else if let Ok(dst_meta) = fs::metadata(dst) {
                if dst_meta.permissions().readonly() {
                    let mut perms = dst_meta.permissions();
                    perms.set_readonly(false);
                    let _ = fs::set_permissions(dst, perms);
                }
            }
            match fs::copy(src, dst) {
                Ok(_) => Ok(()),
                Err(_) => {
                    let old_tmp = dst.with_extension("ogg.old");
                    let _ = fs::remove_file(&old_tmp);
                    let _ = fs::rename(dst, &old_tmp);
                    let res = fs::copy(src, dst).map(|_| ());
                    let _ = fs::remove_file(&old_tmp);
                    res
                }
            }
        };

        if config.sound_theme == crate::config::SoundTheme::Default {
            // Restore vanilla death sounds
            // 1. ouch.ogg (Modern Puff)
            if backup_ouch.is_file() && !Self::is_corrupt_placeholder(&backup_ouch) {
                let _ = safe_copy(&backup_ouch, &ouch_target);
            } else {
                let _ = safe_write(&ouch_target, Self::SOUND_DEFAULT_PUFF);
            }

            // 2. oof.ogg (Vanilla classic oof included in content-sounds.zip)
            if backup_oof.is_file() && !Self::is_corrupt_placeholder(&backup_oof) {
                let _ = safe_copy(&backup_oof, &oof_target);
            } else if oof_target.exists() {
                let _ = safe_write(&oof_target, Self::SOUND_CLASSIC_OOF);
            }

            // 3. Restore ouch.mp3 if it was backed up
            if backup_ouch_mp3.is_file() {
                let _ = safe_copy(&backup_ouch_mp3, &ouch_mp3);
            }

            let _ = fs::remove_dir_all(&backup_dir);
            return Ok(());
        }

        // Create backup of vanilla sounds before first modification if valid (and repair any corrupt backup)
        let _ = fs::create_dir_all(&backup_dir);
        if !backup_ouch.exists() || Self::is_corrupt_placeholder(&backup_ouch) {
            if ouch_target.is_file()
                && !Self::is_corrupt_placeholder(&ouch_target)
                && fs::read(&ouch_target)
                    .map(|b| b != Self::SOUND_MINECRAFT_HURT && b != Self::SOUND_CLASSIC_OOF)
                    .unwrap_or(false)
            {
                let _ = safe_copy(&ouch_target, &backup_ouch);
            } else {
                // If existing ouch was missing, placeholder, or already modded, back up authentic modern puff
                let _ = safe_write(&backup_ouch, Self::SOUND_DEFAULT_PUFF);
            }
        }
        if !backup_oof.exists() || Self::is_corrupt_placeholder(&backup_oof) {
            if oof_target.is_file()
                && !Self::is_corrupt_placeholder(&oof_target)
                && fs::read(&oof_target)
                    .map(|b| b != Self::SOUND_MINECRAFT_HURT)
                    .unwrap_or(false)
            {
                let _ = safe_copy(&oof_target, &backup_oof);
            } else {
                let _ = safe_write(&backup_oof, Self::SOUND_CLASSIC_OOF);
            }
        }
        if ouch_mp3.is_file() && !backup_ouch_mp3.exists() {
            let _ = safe_copy(&ouch_mp3, &backup_ouch_mp3);
            let _ = fs::remove_file(&ouch_mp3);
        }

        // Overwrite both ouch.ogg and oof.ogg (and death.ogg if present) with the chosen sound theme
        match config.sound_theme {
            crate::config::SoundTheme::Default => {}
            crate::config::SoundTheme::ClassicOof => {
                safe_write(&ouch_target, Self::SOUND_CLASSIC_OOF)?;
                safe_write(&oof_target, Self::SOUND_CLASSIC_OOF)?;
                if death_ogg.exists() {
                    let _ = safe_write(&death_ogg, Self::SOUND_CLASSIC_OOF);
                }
            }
            crate::config::SoundTheme::Minecraft => {
                safe_write(&ouch_target, Self::SOUND_MINECRAFT_HURT)?;
                safe_write(&oof_target, Self::SOUND_MINECRAFT_HURT)?;
                if death_ogg.exists() {
                    let _ = safe_write(&death_ogg, Self::SOUND_MINECRAFT_HURT);
                }
            }
            crate::config::SoundTheme::Custom => {
                if let Some(ref path_str) = config.custom_sound_path {
                    let custom_p = PathBuf::from(path_str);
                    if custom_p.exists() && custom_p.is_file() {
                        safe_copy(&custom_p, &ouch_target)?;
                        safe_copy(&custom_p, &oof_target)?;
                        if death_ogg.exists() {
                            let _ = safe_copy(&custom_p, &death_ogg);
                        }
                    }
                }
            }
        }

        Ok(())
    }

    /// Applies sound theme to all installed Roblox versions immediately
    pub fn apply_sound_theme_to_installed(config: &AppConfig) -> std::io::Result<()> {
        Self::clean_corrupt_placeholders();
        let dirs = crate::launcher::updater::RobloxUpdater::get_all_installed_version_dirs();
        if dirs.is_empty() {
            if let Some((_, version_dir)) = crate::launcher::updater::RobloxUpdater::get_installed_version_fast() {
                Self::apply_sound_theme(&version_dir, config)?;
            }
        } else {
            let mut last_err = None;
            let mut any_ok = false;
            for version_dir in dirs {
                match Self::apply_sound_theme(&version_dir, config) {
                    Ok(()) => any_ok = true,
                    Err(e) => last_err = Some(e),
                }
            }
            if !any_ok {
                if let Some(e) = last_err {
                    return Err(e);
                }
            }
        }
        Ok(())
    }

    pub fn ensure_mod_directories() -> std::io::Result<()> {
        let mods_content = Paths::mods_dir().join("content");
        fs::create_dir_all(mods_content.join("sounds"))?;
        fs::create_dir_all(mods_content.join("textures"))?;
        fs::create_dir_all(mods_content.join("fonts"))?;
        fs::create_dir_all(Paths::mod_packs_dir())?;
        Self::clean_corrupt_placeholders();
        Ok(())
    }

    pub const TARGET_CURSOR_FILES: &'static [&'static str] = &[
        "ArrowCursor.png",
        "ArrowFarCursor.png",
    ];

    fn crc32(data: &[u8]) -> u32 {
        let mut crc: u32 = 0xFFFF_FFFF;
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }

    fn adler32(data: &[u8]) -> u32 {
        const MOD: u32 = 65521;
        let mut s1: u32 = 1;
        let mut s2: u32 = 0;
        for &b in data {
            s1 = (s1 + b as u32) % MOD;
            s2 = (s2 + s1) % MOD;
        }
        (s2 << 16) | s1
    }

    fn push_png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], payload: &[u8]) {
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(tag);
        out.extend_from_slice(payload);
        let mut crc_buf = Vec::with_capacity(4 + payload.len());
        crc_buf.extend_from_slice(tag);
        crc_buf.extend_from_slice(payload);
        out.extend_from_slice(&Self::crc32(&crc_buf).to_be_bytes());
    }

    fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
        let stride = (width * 4) as usize;
        let mut raw = Vec::with_capacity((stride + 1) * height as usize);
        for y in 0..height as usize {
            raw.push(0); // filter type None
            raw.extend_from_slice(&rgba[y * stride..(y + 1) * stride]);
        }

        // Uncompressed zlib wrapper (max block size 65535; our 32x32 scanlines = ~4.1 KB)
        let mut zlib = Vec::with_capacity(raw.len() + 16);
        zlib.push(0x78);
        zlib.push(0x01);
        let len = raw.len() as u16;
        zlib.push(0x01); // BFINAL=1, BTYPE=00 (stored)
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(&raw);
        zlib.extend_from_slice(&Self::adler32(&raw).to_be_bytes());

        let mut png = Vec::with_capacity(zlib.len() + 64);
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n");

        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.push(8); // bit depth
        ihdr.push(6); // color type RGBA
        ihdr.push(0);
        ihdr.push(0);
        ihdr.push(0);
        Self::push_png_chunk(&mut png, b"IHDR", &ihdr);
        Self::push_png_chunk(&mut png, b"IDAT", &zlib);
        Self::push_png_chunk(&mut png, b"IEND", &[]);
        png
    }

    fn set_rgba_px(buf: &mut [u8], size: usize, x: isize, y: isize, r: u8, g: u8, b: u8, a: u8) {
        if x >= 0 && y >= 0 && (x as usize) < size && (y as usize) < size {
            let idx = (y as usize * size + x as usize) * 4;
            buf[idx] = r;
            buf[idx + 1] = g;
            buf[idx + 2] = b;
            buf[idx + 3] = a;
        }
    }

    /// Generates raw RGBA pixels `(width, height, rgba_bytes)` for built-in cursor presets at 64x64 native resolution
    /// with the active hotspot centered at `(32, 32)` to match Roblox's engine cursor alignment.
    pub fn generate_builtin_cursor_rgba(theme: &CursorTheme) -> Option<(u32, u32, Vec<u8>)> {
        const SIZE: usize = 64;
        let mut buf = vec![0u8; SIZE * SIZE * 4];

        match theme {
            CursorTheme::Classic2006 => {
                // Classic pointed arrow whose tip begins cleanly at center (32, 32)
                let ox = 32isize;
                let oy = 32isize;
                for dy in 0..=21isize {
                    let max_dx = if dy <= 14 { dy } else { 14 - (dy - 14) };
                    for dx in 0..=max_dx {
                        Self::set_rgba_px(&mut buf, SIZE, ox + dx, oy + dy, 255, 255, 255, 255);
                    }
                }
                for dy in 13..=25isize {
                    let sx = ox + 6 + (dy - 13) / 2;
                    Self::set_rgba_px(&mut buf, SIZE, sx, oy + dy, 255, 255, 255, 255);
                    Self::set_rgba_px(&mut buf, SIZE, sx + 1, oy + dy, 255, 255, 255, 255);
                    Self::set_rgba_px(&mut buf, SIZE, sx + 2, oy + dy, 255, 255, 255, 255);
                }
                // Crisp 1px dark outline + subtle 1px outer AA fringe
                let snapshot = buf.clone();
                for y in 0..SIZE as isize {
                    for x in 0..SIZE as isize {
                        let idx = (y as usize * SIZE + x as usize) * 4;
                        if snapshot[idx + 3] == 0 {
                            let mut card_adj = false;
                            let mut diag_adj = false;
                            for dy in -1..=1isize {
                                for dx in -1..=1isize {
                                    if dx == 0 && dy == 0 {
                                        continue;
                                    }
                                    let nx = x + dx;
                                    let ny = y + dy;
                                    if nx >= 0 && ny >= 0 && (nx as usize) < SIZE && (ny as usize) < SIZE {
                                        let nidx = (ny as usize * SIZE + nx as usize) * 4;
                                        if snapshot[nidx + 3] == 255 {
                                            if dx == 0 || dy == 0 {
                                                card_adj = true;
                                            } else {
                                                diag_adj = true;
                                            }
                                        }
                                    }
                                }
                            }
                            if card_adj {
                                Self::set_rgba_px(&mut buf, SIZE, x, y, 16, 18, 24, 255);
                            } else if diag_adj {
                                Self::set_rgba_px(&mut buf, SIZE, x, y, 16, 18, 24, 150);
                            }
                        }
                    }
                }
                Some((SIZE as u32, SIZE as u32, buf))
            }
            CursorTheme::Crosshair => {
                // Crisp 64x64 reticle centered identically at (32, 32)
                let c = 32isize;
                for d in [-10isize, -9, -8, -7, -6, -5, -4, 4, 5, 6, 7, 8, 9, 10] {
                    for off in -1..=1isize {
                        Self::set_rgba_px(&mut buf, SIZE, c + d, c + off, 12, 16, 22, 230);
                        Self::set_rgba_px(&mut buf, SIZE, c + off, c + d, 12, 16, 22, 230);
                    }
                }
                for d in [-9isize, -8, -7, -6, -5, 5, 6, 7, 8, 9] {
                    Self::set_rgba_px(&mut buf, SIZE, c + d, c, 0, 225, 255, 255);
                    Self::set_rgba_px(&mut buf, SIZE, c, c + d, 0, 225, 255, 255);
                }
                for dy in -1..=1isize {
                    for dx in -1..=1isize {
                        let a = if dx == 0 && dy == 0 { 255 } else { 140 };
                        Self::set_rgba_px(&mut buf, SIZE, c + dx, c + dy, 255, 255, 255, a);
                    }
                }
                Some((SIZE as u32, SIZE as u32, buf))
            }
            CursorTheme::Default | CursorTheme::Custom => None,
        }
    }

    /// Generates procedural RGBA PNG bytes for built-in cursor presets.
    pub fn generate_builtin_cursor_png(theme: &CursorTheme) -> Option<Vec<u8>> {
        let (w, h, rgba) = Self::generate_builtin_cursor_rgba(theme)?;
        Some(Self::encode_rgba_png(w, h, &rgba))
    }

    /// Decodes a PNG image file into `(width, height, rgba_bytes)`.
    pub fn decode_png_rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
        let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
            .map_err(|e| format!("Invalid PNG cursor image: {}", e))?;
        let rgba = img.to_rgba8();
        let (w, h) = rgba.dimensions();
        if w == 0 || h == 0 {
            return Err("PNG image has zero dimensions.".to_string());
        }
        Ok((w, h, rgba.into_raw()))
    }

    /// Returns the normalized `(hx, hy)` cursor hotspot inside `[0.0..=1.0]` for aligning the texture
    /// cleanly to the pointer. Roblox renders `ArrowCursor.png` centered at `(width/2, height/2)`.
    pub fn detect_cursor_hotspot_norm(
        width: u32,
        height: u32,
        rgba: &[u8],
        theme: &CursorTheme,
    ) -> [f32; 2] {
        if *theme != CursorTheme::Custom || width == 0 || height == 0 {
            return [0.5, 0.5];
        }
        // If custom PNG already has a Roblox-style transparent margin around the top-left corner,
        // Roblox places it centered at (0.5, 0.5). Only tight top-left cropped PNGs anchor near (0, 0).
        let border_x = (width as usize / 6).max(2);
        let border_y = (height as usize / 6).max(2);
        let mut top_left_opaque = false;
        for y in 0..border_y.min(height as usize) {
            for x in 0..border_x.min(width as usize) {
                let idx = (y * width as usize + x) * 4;
                if rgba.get(idx + 3).copied().unwrap_or(0) > 20 {
                    top_left_opaque = true;
                    break;
                }
            }
            if top_left_opaque {
                break;
            }
        }
        if top_left_opaque {
            [0.06, 0.06]
        } else {
            [0.5, 0.5]
        }
    }

    /// Loads RGBA preview pixels `(width, height, rgba, source_label)` for the active cursor theme.
    pub fn load_cursor_preview_rgba(
        config: &AppConfig,
    ) -> Result<(u32, u32, Vec<u8>, String), String> {
        match config.cursor_theme {
            CursorTheme::Classic2006 => {
                let (w, h, rgba) = Self::generate_builtin_cursor_rgba(&CursorTheme::Classic2006)
                    .ok_or_else(|| "Failed to build Classic 2006 preview".to_string())?;
                Ok((w, h, rgba, "Classic 2006 Built-in Cursor".to_string()))
            }
            CursorTheme::Crosshair => {
                let (w, h, rgba) = Self::generate_builtin_cursor_rgba(&CursorTheme::Crosshair)
                    .ok_or_else(|| "Failed to build Crosshair preview".to_string())?;
                Ok((w, h, rgba, "Precision Cyan Crosshair Built-in".to_string()))
            }
            CursorTheme::Custom => {
                let path_str = config
                    .custom_cursor_path
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .ok_or_else(|| "No custom .png cursor selected yet.".to_string())?;
                let path = Path::new(path_str);
                let bytes = fs::read(path)
                    .map_err(|e| format!("Could not read cursor file: {}", e))?;
                let (w, h, rgba) = Self::decode_png_rgba(&bytes)?;
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Custom.png");
                Ok((w, h, rgba, format!("Custom File: {}", name)))
            }
            CursorTheme::Default => {
                if !crate::launcher::gpu_driver::is_test_harness_active() {
                    if let Some((_, ver_dir)) =
                        crate::launcher::updater::RobloxUpdater::resolve_player_version_for_launch(config)
                    {
                        let cursors = ver_dir
                            .join("content")
                            .join("textures")
                            .join("Cursors")
                            .join("KeyboardMouse");
                        let backup_arrow = cursors.join(".backup_cursors").join("ArrowCursor.png");
                        let live_arrow = cursors.join("ArrowCursor.png");
                        for candidate in [backup_arrow, live_arrow] {
                            if candidate.is_file() {
                                if let Ok(bytes) = fs::read(&candidate) {
                                    if let Ok((w, h, rgba)) = Self::decode_png_rgba(&bytes) {
                                        return Ok((
                                            w,
                                            h,
                                            rgba,
                                            "Vanilla Roblox Default (ArrowCursor.png)".to_string(),
                                        ));
                                    }
                                }
                            }
                        }
                    }
                }
                // Fallback neutral dark Roblox-style pointer preview when local Roblox files are absent
                let (w, h, mut rgba) = Self::generate_builtin_cursor_rgba(&CursorTheme::Classic2006)
                    .unwrap_or((64, 64, vec![0; 64 * 64 * 4]));
                for px in rgba.chunks_exact_mut(4) {
                    if px[3] > 0 && px[0] > 200 && px[1] > 200 && px[2] > 200 {
                        px[0] = 36;
                        px[1] = 40;
                        px[2] = 48;
                    } else if px[3] > 0 {
                        px[0] = 235;
                        px[1] = 240;
                        px[2] = 250;
                    }
                }
                Ok((w, h, rgba, "Vanilla Roblox Default (Preview)".to_string()))
            }
        }
    }

    pub fn apply_cursor_theme(version_dir: &Path, config: &AppConfig) -> std::io::Result<()> {
        let cursors_dir = version_dir
            .join("content")
            .join("textures")
            .join("Cursors")
            .join("KeyboardMouse");
        if !cursors_dir.exists() {
            return Ok(());
        }
        let backup_dir = cursors_dir.join(".backup_cursors");

        if config.cursor_theme == CursorTheme::Default {
            if backup_dir.exists() {
                for file_name in Self::TARGET_CURSOR_FILES {
                    let b = backup_dir.join(file_name);
                    let dst = cursors_dir.join(file_name);
                    if b.is_file() {
                        let _ = fs::copy(&b, &dst);
                    }
                }
            }
            return Ok(());
        }

        let payload = match config.cursor_theme {
            CursorTheme::Classic2006 | CursorTheme::Crosshair => {
                Self::generate_builtin_cursor_png(&config.cursor_theme)
            }
            CursorTheme::Custom => config
                .custom_cursor_path
                .as_deref()
                .map(PathBuf::from)
                .filter(|p| p.is_file())
                .and_then(|p| fs::read(&p).ok())
                .filter(|bytes| bytes.starts_with(b"\x89PNG\r\n\x1a\n")),
            CursorTheme::Default => None,
        };

        if let Some(png_bytes) = payload {
            if !backup_dir.exists() {
                let _ = fs::create_dir_all(&backup_dir);
                for file_name in Self::TARGET_CURSOR_FILES {
                    let orig = cursors_dir.join(file_name);
                    let b = backup_dir.join(file_name);
                    if orig.is_file() && !b.exists() {
                        let _ = fs::copy(&orig, &b);
                    }
                }
            }
            for file_name in Self::TARGET_CURSOR_FILES {
                let dst = cursors_dir.join(file_name);
                if fs::read(&dst).ok().as_deref() != Some(png_bytes.as_slice()) {
                    let _ = fs::write(&dst, &png_bytes);
                }
            }
        }
        Ok(())
    }

    pub fn apply_cursor_theme_to_installed(config: &AppConfig) -> std::io::Result<()> {
        let dirs = crate::launcher::updater::RobloxUpdater::get_all_installed_version_dirs();
        if dirs.is_empty() {
            if let Some((_, version_dir)) = crate::launcher::updater::RobloxUpdater::get_installed_version_fast() {
                Self::apply_cursor_theme(&version_dir, config)?;
            }
        } else {
            for version_dir in dirs {
                let _ = Self::apply_cursor_theme(&version_dir, config);
            }
        }
        Ok(())
    }

    pub fn scan_mod_packs(config: &AppConfig) -> (Vec<ModPackInfo>, Vec<ModConflict>) {
        Self::scan_mod_packs_in(&Paths::mod_packs_dir(), config)
    }

    pub fn scan_mod_packs_in(
        packs_dir: &Path,
        config: &AppConfig,
    ) -> (Vec<ModPackInfo>, Vec<ModConflict>) {
        let mut packs = Vec::new();
        let disabled: HashSet<String> = config
            .disabled_mod_packs
            .iter()
            .map(|n| n.to_ascii_lowercase())
            .collect();

        if let Ok(entries) = fs::read_dir(packs_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                let enabled = !disabled.contains(&name.to_ascii_lowercase());
                let mut rel_paths = Vec::new();
                let mut total_bytes = 0u64;

                let walk_root = if path.join("content").is_dir() {
                    path.join("content")
                } else {
                    path.clone()
                };
                Self::collect_pack_rel_paths(&walk_root, &walk_root, &mut rel_paths, &mut total_bytes);
                rel_paths.sort();

                packs.push(ModPackInfo {
                    name,
                    path,
                    enabled,
                    file_count: rel_paths.len(),
                    total_bytes,
                    rel_paths,
                });
            }
        }

        packs.sort_by_key(|p| p.name.to_ascii_lowercase());

        // Detect file-path conflicts across enabled packs
        let mut by_rel: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for p in &packs {
            if !p.enabled {
                continue;
            }
            for rel in &p.rel_paths {
                by_rel
                    .entry(rel.to_ascii_lowercase())
                    .or_default()
                    .push(p.name.clone());
            }
        }
        let conflicts = by_rel
            .into_iter()
            .filter(|(_, owners)| owners.len() > 1)
            .map(|(rel_path, packs)| ModConflict { rel_path, packs })
            .collect();

        (packs, conflicts)
    }

    fn collect_pack_rel_paths(
        root: &Path,
        cur: &Path,
        out: &mut Vec<String>,
        total_bytes: &mut u64,
    ) {
        if let Ok(entries) = fs::read_dir(cur) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    Self::collect_pack_rel_paths(root, &p, out, total_bytes);
                } else if p.is_file() && !Self::is_corrupt_placeholder(&p) {
                    *total_bytes = total_bytes
                        .saturating_add(entry.metadata().map(|m| m.len()).unwrap_or(0));
                    if let Ok(rel) = p.strip_prefix(root) {
                        out.push(rel.to_string_lossy().replace('\\', "/"));
                    }
                }
            }
        }
    }

    pub fn create_mod_pack(name: &str) -> Result<PathBuf, String> {
        let sanitized = crate::profiles::ProfileManager::sanitize_profile_name(name)
            .ok_or_else(|| "Enter a valid pack name (letters/numbers).".to_string())?;
        let pack_dir = Paths::mod_packs_dir().join(&sanitized);
        fs::create_dir_all(pack_dir.join("content").join("textures"))
            .map_err(|e| format!("Failed to create mod pack folder: {}", e))?;
        Ok(pack_dir)
    }

    /// Returns true if either a custom sound, font, or cursor theme is selected in configuration
    #[allow(dead_code)]
    pub fn has_theme_mods(config: &AppConfig) -> bool {
        config.font_theme != FontTheme::Default
            || config.sound_theme != crate::config::SoundTheme::Default
            || config.cursor_theme != CursorTheme::Default
    }

    /// Returns true if either theme mods, enabled mod packs, or loose mod files are active
    #[allow(dead_code)]
    pub fn has_active_mods(config: &AppConfig) -> bool {
        if Self::has_theme_mods(config) || Self::has_custom_mod_files() {
            return true;
        }
        let (packs, _) = Self::scan_mod_packs(config);
        packs.iter().any(|p| p.enabled && p.file_count > 0)
    }

    /// Fast check to see if user has placed any actual mod files
    pub fn has_custom_mod_files() -> bool {
        let source_content = Paths::mods_dir().join("content");
        if !source_content.exists() {
            return false;
        }
        Self::dir_has_files(&source_content)
    }

    fn dir_has_files(dir: &Path) -> bool {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() {
                    if Self::is_corrupt_placeholder(&path) {
                        let _ = fs::remove_file(&path);
                        continue;
                    }
                    return true;
                } else if path.is_dir() && Self::dir_has_files(&path) {
                    return true;
                }
            }
        }
        false
    }

    pub fn apply_mods(version_dir: &Path, config: &AppConfig) -> std::io::Result<()> {
        // 1. Purge any corrupt placeholders from mods directory
        Self::clean_corrupt_placeholders();

        let target_content = version_dir.join("content");

        // 2. Apply enabled Mod Packs in alphabetical order first
        let (packs, _) = Self::scan_mod_packs(config);
        for pack in packs {
            if !pack.enabled || pack.file_count == 0 {
                continue;
            }
            let pack_src = if pack.path.join("content").is_dir() {
                pack.path.join("content")
            } else {
                pack.path.clone()
            };
            let _ = Self::copy_recursive_parallel(&pack_src, &target_content, config);
        }

        // 3. Mirror loose user asset files from OxideStrap mods/content directory
        let source_content = Paths::mods_dir().join("content");
        if source_content.exists() && Self::has_custom_mod_files() {
            Self::copy_recursive_parallel(&source_content, &target_content, config)?;
        }

        // 4. Apply or restore font theme
        let _ = Self::apply_font_theme(version_dir, config);

        // 5. Apply or restore sound theme (applied AFTER loose mod copying so explicit sound themes
        // like Minecraft or ClassicOof unconditionally overwrite any loose files)
        let _ = Self::apply_sound_theme(version_dir, config);

        // 6. Apply or restore mouse cursor theme
        let _ = Self::apply_cursor_theme(version_dir, config);

        Ok(())
    }

    fn collect_files(
        src: &Path,
        dst: &Path,
        files: &mut Vec<(std::path::PathBuf, std::path::PathBuf)>,
        config: &AppConfig,
    ) -> std::io::Result<()> {
        if !src.is_dir() {
            if !Self::is_corrupt_placeholder(src) {
                // If a sound theme is explicitly active, do not allow loose sound mod files to override it
                if config.sound_theme != crate::config::SoundTheme::Default {
                    let file_name = src.file_name().and_then(|f| f.to_str()).unwrap_or("");
                    if file_name.eq_ignore_ascii_case("ouch.ogg")
                        || file_name.eq_ignore_ascii_case("oof.ogg")
                        || file_name.eq_ignore_ascii_case("ouch.mp3")
                        || file_name.eq_ignore_ascii_case("death.ogg")
                    {
                        return Ok(());
                    }
                }
                files.push((src.to_path_buf(), dst.to_path_buf()));
            }
            return Ok(());
        }

        for entry in fs::read_dir(src)? {
            let entry = entry?;
            let path = entry.path();
            let dest_path = dst.join(entry.file_name());

            if path.is_dir() {
                Self::collect_files(&path, &dest_path, files, config)?;
            } else if !Self::is_corrupt_placeholder(&path) {
                if config.sound_theme != crate::config::SoundTheme::Default {
                    let file_name = path.file_name().and_then(|f| f.to_str()).unwrap_or("");
                    if file_name.eq_ignore_ascii_case("ouch.ogg")
                        || file_name.eq_ignore_ascii_case("oof.ogg")
                        || file_name.eq_ignore_ascii_case("ouch.mp3")
                        || file_name.eq_ignore_ascii_case("death.ogg")
                    {
                        continue;
                    }
                }
                files.push((path, dest_path));
            }
        }
        Ok(())
    }

    fn copy_recursive_parallel(src: &Path, dst: &Path, config: &AppConfig) -> std::io::Result<()> {
        use rayon::prelude::*;

        let mut files = Vec::new();
        Self::collect_files(src, dst, &mut files, config)?;

        // Pre-create all unique destination directories sequentially to eliminate directory lock contention
        let mut dirs: Vec<_> = files.iter().filter_map(|(_, d)| d.parent()).collect();
        dirs.sort();
        dirs.dedup();
        for dir in dirs {
            let _ = fs::create_dir_all(dir);
        }

        files.par_iter().try_for_each(|(src_path, dest_path)| {
            fs::copy(src_path, dest_path).map(|_| ()).or_else(|e| {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    Ok(())
                } else {
                    Err(e)
                }
            })
        })
    }

    pub fn open_mods_folder() -> Result<(), String> {
        let _ = Self::ensure_mod_directories();
        let path = Paths::mods_dir();
        open::that(&path).map_err(|e| format!("Failed to open mods directory: {}", e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_asset_mod_manager_directories() {
        let res = AssetModManager::ensure_mod_directories();
        assert!(res.is_ok());
        let sounds = Paths::mods_dir().join("content").join("sounds");
        assert!(sounds.exists());
    }

    #[test]
    fn test_parallel_mod_copy() {
        let temp_src = std::env::temp_dir().join("oxidestrap_mod_test_src");
        let temp_dst = std::env::temp_dir().join("oxidestrap_mod_test_dst");
        let _ = fs::remove_dir_all(&temp_src);
        let _ = fs::remove_dir_all(&temp_dst);

        fs::create_dir_all(temp_src.join("sub")).unwrap();
        fs::write(temp_src.join("file1.txt"), "hello mod 1").unwrap();
        fs::write(temp_src.join("sub").join("file2.txt"), "hello mod 2").unwrap();

        let config = AppConfig::default();
        AssetModManager::copy_recursive_parallel(&temp_src, &temp_dst, &config).unwrap();

        assert_eq!(fs::read_to_string(temp_dst.join("file1.txt")).unwrap(), "hello mod 1");
        assert_eq!(fs::read_to_string(temp_dst.join("sub").join("file2.txt")).unwrap(), "hello mod 2");

        let _ = fs::remove_dir_all(&temp_src);
        let _ = fs::remove_dir_all(&temp_dst);
    }

    #[test]
    fn test_font_theme_resolution_and_custom_override() {
        let mut config = AppConfig::default();
        config.font_theme = FontTheme::ComicSans;
        let resolved = AssetModManager::resolve_font_source(&config);
        if PathBuf::from(r"C:\Windows\Fonts\comic.ttf").exists() {
            assert!(resolved.is_some());
            assert!(resolved.unwrap().to_string_lossy().contains("comic.ttf"));
        }

        // Custom font resolution
        let temp_font = std::env::temp_dir().join(format!("test_custom_font_{}.ttf", std::process::id()));
        let _ = fs::write(&temp_font, "fake font data");
        config.font_theme = FontTheme::Custom;
        config.custom_font_path = Some(temp_font.to_string_lossy().to_string());
        let custom_resolved = AssetModManager::resolve_font_source(&config);
        assert_eq!(custom_resolved, Some(temp_font.clone()));

        let _ = fs::remove_file(&temp_font);
    }

    #[test]
    fn test_apply_and_restore_font_theme_lifecycle() {
        let temp_version = std::env::temp_dir().join(format!("oxidestrap_font_test_{}", std::process::id()));
        let fonts_dir = temp_version.join("content").join("fonts");
        let families_dir = fonts_dir.join("families");
        let _ = fs::create_dir_all(&families_dir);

        // Populate fake vanilla fonts
        fs::write(fonts_dir.join("BuilderSans-Regular.otf"), "vanilla builder sans").unwrap();
        fs::write(fonts_dir.join("SourceSansPro-Regular.ttf"), "vanilla source sans").unwrap();
        fs::write(families_dir.join("BuilderSans.json"), r#"{"name": "Builder Sans"}"#).unwrap();

        // Create a custom font file
        let custom_font = temp_version.join("MyCustomFont.ttf");
        fs::write(&custom_font, "custom font binary bytes").unwrap();

        let mut config = AppConfig::default();
        config.font_theme = FontTheme::Custom;
        config.custom_font_path = Some(custom_font.to_string_lossy().to_string());

        // 1. Apply custom font
        AssetModManager::apply_font_theme(&temp_version, &config).unwrap();

        // Verify target file was replaced with custom font content
        assert_eq!(fs::read_to_string(fonts_dir.join("BuilderSans-Regular.otf")).unwrap(), "custom font binary bytes");
        assert_eq!(fs::read_to_string(fonts_dir.join("SourceSansPro-Regular.ttf")).unwrap(), "custom font binary bytes");

        // Verify backup was created
        let backup_dir = fonts_dir.join(".vanilla_backup");
        assert!(backup_dir.exists());
        assert_eq!(fs::read_to_string(backup_dir.join("BuilderSans-Regular.otf")).unwrap(), "vanilla builder sans");

        // 2. Revert to Default font
        config.font_theme = FontTheme::Default;
        config.custom_font_path = None;
        AssetModManager::apply_font_theme(&temp_version, &config).unwrap();

        // Verify original vanilla content was restored and backup removed
        assert_eq!(fs::read_to_string(fonts_dir.join("BuilderSans-Regular.otf")).unwrap(), "vanilla builder sans");
        assert_eq!(fs::read_to_string(fonts_dir.join("SourceSansPro-Regular.ttf")).unwrap(), "vanilla source sans");
        assert!(!backup_dir.exists());

        let _ = fs::remove_dir_all(&temp_version);
    }

    #[test]
    fn test_apply_sound_and_font_mods_skip_unchanged_rewrites() {
        let temp_version = std::env::temp_dir().join(format!("oxidestrap_skip_write_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_version);
        let fonts_dir = temp_version.join("content").join("fonts");
        let families_dir = fonts_dir.join("families");
        let sounds_dir = temp_version.join("content").join("sounds");
        fs::create_dir_all(&families_dir).unwrap();
        fs::create_dir_all(&sounds_dir).unwrap();

        fs::write(fonts_dir.join("BuilderSans-Regular.otf"), "vanilla").unwrap();
        fs::write(families_dir.join("BuilderSans.json"), r#"{"name": "Builder Sans"}"#).unwrap();

        let custom_font = temp_version.join("CustomSkipTest.ttf");
        fs::write(&custom_font, "skip_test_font_payload_v1").unwrap();

        let mut config = AppConfig::default();
        config.font_theme = FontTheme::Custom;
        config.custom_font_path = Some(custom_font.to_string_lossy().to_string());
        config.sound_theme = crate::config::SoundTheme::Minecraft;

        // First apply writes custom font & minecraft ouch/oof
        AssetModManager::apply_font_theme(&temp_version, &config).unwrap();
        AssetModManager::apply_sound_theme(&temp_version, &config).unwrap();

        let font_target = fonts_dir.join("BuilderSans-Regular.otf");
        let sound_target = sounds_dir.join("ouch.ogg");
        assert_eq!(fs::read(&sound_target).unwrap(), AssetModManager::SOUND_MINECRAFT_HURT);

        // Mark targets read-only; unchanged second pass must skip writes without failing or rewriting
        for p in [&font_target, &sound_target] {
            let mut perms = fs::metadata(p).unwrap().permissions();
            perms.set_readonly(true);
            fs::set_permissions(p, perms).unwrap();
        }
        let m_font_1 = fs::metadata(&font_target).unwrap().modified().unwrap();
        let m_sound_1 = fs::metadata(&sound_target).unwrap().modified().unwrap();

        std::thread::sleep(std::time::Duration::from_millis(30));
        AssetModManager::apply_font_theme(&temp_version, &config).unwrap();
        AssetModManager::apply_sound_theme(&temp_version, &config).unwrap();

        assert_eq!(fs::metadata(&font_target).unwrap().modified().unwrap(), m_font_1);
        assert_eq!(fs::metadata(&sound_target).unwrap().modified().unwrap(), m_sound_1);

        for p in [&font_target, &sound_target] {
            if let Ok(m) = fs::metadata(p) {
                let mut perms = m.permissions();
                perms.set_readonly(false);
                let _ = fs::set_permissions(p, perms);
            }
        }
        let _ = fs::remove_dir_all(&temp_version);
    }

    #[test]
    fn test_mod_packs_conflict_detection_and_cursor_theme_lifecycle() {
        let temp_root = std::env::temp_dir().join(format!(
            "oxidestrap_modpack_cursor_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_root);

        let packs_dir = temp_root.join("packs");
        let pack_a_tex = packs_dir.join("AlphaSky").join("content").join("textures");
        let pack_b_tex = packs_dir.join("BetaSky").join("content").join("textures");
        fs::create_dir_all(&pack_a_tex).unwrap();
        fs::create_dir_all(&pack_b_tex).unwrap();
        fs::write(pack_a_tex.join("sky_up.png"), b"PNG_A").unwrap();
        fs::write(pack_b_tex.join("sky_up.png"), b"PNG_B").unwrap();

        let mut cfg = AppConfig::default();
        let (packs, conflicts) = AssetModManager::scan_mod_packs_in(&packs_dir, &cfg);
        assert_eq!(packs.len(), 2);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].packs, vec!["AlphaSky".to_string(), "BetaSky".to_string()]);

        // Disabling BetaSky resolves the file conflict without deleting pack files
        cfg.disabled_mod_packs.push("BetaSky".to_string());
        let (packs2, conflicts2) = AssetModManager::scan_mod_packs_in(&packs_dir, &cfg);
        assert_eq!(packs2.iter().filter(|p| p.enabled).count(), 1);
        assert!(conflicts2.is_empty());

        // Procedural cursor theme writes valid PNG + backs up & restores vanilla cursor
        let cursors_dir = temp_root
            .join("version")
            .join("content")
            .join("textures")
            .join("Cursors")
            .join("KeyboardMouse");
        fs::create_dir_all(&cursors_dir).unwrap();
        fs::write(cursors_dir.join("ArrowCursor.png"), b"vanilla_arrow").unwrap();
        fs::write(cursors_dir.join("ArrowFarCursor.png"), b"vanilla_far").unwrap();

        cfg.cursor_theme = CursorTheme::Crosshair;
        let (cw, ch, crgba, clabel) = AssetModManager::load_cursor_preview_rgba(&cfg).unwrap();
        assert_eq!((cw, ch), (64, 64));
        assert_eq!(crgba.len(), 64 * 64 * 4);
        assert!(clabel.contains("Crosshair"));
        assert_eq!(
            AssetModManager::detect_cursor_hotspot_norm(cw, ch, &crgba, &cfg.cursor_theme),
            [0.5, 0.5]
        );

        AssetModManager::apply_cursor_theme(&temp_root.join("version"), &cfg).unwrap();
        let written = fs::read(cursors_dir.join("ArrowCursor.png")).unwrap();
        assert!(written.starts_with(b"\x89PNG\r\n\x1a\n"));

        // Custom PNG decoding & preview support
        let custom_png_path = temp_root.join("my_custom_cursor.png");
        fs::write(&custom_png_path, &written).unwrap();
        cfg.cursor_theme = CursorTheme::Custom;
        cfg.custom_cursor_path = Some(custom_png_path.to_string_lossy().to_string());
        let (pw, ph, prgba, plabel) = AssetModManager::load_cursor_preview_rgba(&cfg).unwrap();
        assert_eq!((pw, ph), (64, 64));
        assert_eq!(prgba.len(), 64 * 64 * 4);
        assert!(plabel.contains("my_custom_cursor.png"));
        assert_eq!(
            AssetModManager::detect_cursor_hotspot_norm(pw, ph, &prgba, &cfg.cursor_theme),
            [0.5, 0.5]
        );

        cfg.cursor_theme = CursorTheme::Default;
        AssetModManager::apply_cursor_theme(&temp_root.join("version"), &cfg).unwrap();
        assert_eq!(fs::read(cursors_dir.join("ArrowCursor.png")).unwrap(), b"vanilla_arrow");

        let _ = fs::remove_dir_all(&temp_root);
    }
}

