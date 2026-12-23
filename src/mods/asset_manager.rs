use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use crate::config::{AppConfig, CursorRole, CursorSlotConfig, CursorTheme, FontTheme, Paths};

const MAX_PACK_ENTRIES: usize = 10_000;
const MAX_PACK_ENTRY_BYTES: u64 = 256 * 1024 * 1024;
const MAX_PACK_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
const STREAM_IO_BUF_SIZE: usize = 64 * 1024;
static PACK_STAGING_SEQ: AtomicU64 = AtomicU64::new(0);

fn read_chunk_full_or_eof(file: &mut fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut filled = 0usize;
    while filled < buf.len() {
        match file.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}

/// Compares two files on disk using lockstep 64 KB streaming buffers after a fast length check,
/// avoiding multi-megabyte full-file allocations in RAM.
pub fn files_equal_streaming(a: &std::path::Path, b: &std::path::Path) -> std::io::Result<bool> {
    let meta_a = fs::metadata(a)?;
    let meta_b = fs::metadata(b)?;
    if !meta_a.is_file() || !meta_b.is_file() || meta_a.len() != meta_b.len() {
        return Ok(false);
    }
    if meta_a.len() == 0 {
        return Ok(true);
    }

    let mut fa = fs::File::open(a)?;
    let mut fb = fs::File::open(b)?;
    let mut buf_a = vec![0u8; STREAM_IO_BUF_SIZE];
    let mut buf_b = vec![0u8; STREAM_IO_BUF_SIZE];

    loop {
        let na = read_chunk_full_or_eof(&mut fa, &mut buf_a)?;
        let nb = read_chunk_full_or_eof(&mut fb, &mut buf_b)?;
        if na != nb {
            return Ok(false);
        }
        if na == 0 {
            return Ok(true);
        }
        if buf_a[..na] != buf_b[..nb] {
            return Ok(false);
        }
    }
}

/// Compares a file on disk against an in-memory byte slice using a 64 KB streaming buffer
/// after a fast length check.
pub fn file_equals_slice_streaming(path: &std::path::Path, expected: &[u8]) -> std::io::Result<bool> {
    let meta = fs::metadata(path)?;
    if !meta.is_file() || meta.len() != expected.len() as u64 {
        return Ok(false);
    }
    if expected.is_empty() {
        return Ok(true);
    }

    let mut f = fs::File::open(path)?;
    let mut buf = vec![0u8; STREAM_IO_BUF_SIZE];
    let mut offset = 0usize;

    loop {
        let n = read_chunk_full_or_eof(&mut f, &mut buf)?;
        if n == 0 {
            return Ok(offset == expected.len());
        }
        let end = offset.saturating_add(n);
        if end > expected.len() || buf[..n] != expected[offset..end] {
            return Ok(false);
        }
        offset = end;
    }
}

fn extract_zip_entry_streaming_bounded<R: Read>(
    entry: &mut R,
    out_path: &Path,
    norm_rel: &Path,
    copy_buf: &mut [u8],
    max_entry_bytes: u64,
    max_total_bytes: u64,
    extracted_total: &mut u64,
) -> Result<(), String> {
    let out_file = fs::File::create(out_path)
        .map_err(|e| format!("Failed to create staged pack file {:?}: {}", norm_rel, e))?;
    let mut writer = BufWriter::with_capacity(STREAM_IO_BUF_SIZE, out_file);
    let mut entry_written: u64 = 0;

    loop {
        let n = match entry.read(copy_buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => {
                return Err(format!(
                    "Failed to extract archive entry {:?}: {}",
                    norm_rel, e
                ));
            }
        };
        entry_written = entry_written.saturating_add(n as u64);
        if entry_written > max_entry_bytes {
            return Err(format!(
                "Archive entry {:?} exceeded size limit during decompression.",
                norm_rel
            ));
        }
        *extracted_total = extracted_total.saturating_add(n as u64);
        if *extracted_total > max_total_bytes {
            return Err(
                "Mod pack archive exceeded total uncompressed size limit during extraction."
                    .to_string(),
            );
        }
        writer
            .write_all(&copy_buf[..n])
            .map_err(|e| format!("Failed to write staged pack file {:?}: {}", norm_rel, e))?;
    }

    writer
        .flush()
        .map_err(|e| format!("Failed to flush staged pack file {:?}: {}", norm_rel, e))
}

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

impl ModConflict {
    /// Highest-priority enabled pack that wins for `rel_path`.
    pub fn winner(&self) -> Option<&str> {
        self.packs.first().map(String::as_str)
    }
}

struct PackStagingGuard {
    path: PathBuf,
    active: bool,
}

impl PackStagingGuard {
    fn new(path: PathBuf) -> std::io::Result<Self> {
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path)?;
        Ok(Self { path, active: true })
    }

    fn disarm(&mut self) {
        self.active = false;
    }
}

impl Drop for PackStagingGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct ModDeployManifest {
    overwritten: Vec<String>,
    added: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mod_fingerprint: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub deployed_sizes: BTreeMap<String, u64>,
}

struct CollectedDeployFile {
    src: PathBuf,
    dst: PathBuf,
    rel_str: String,
    size: u64,
    mtime_secs: u64,
    mtime_nanos: u32,
}

pub struct AssetModManager;

impl AssetModManager {
    fn clear_readonly_if_set(path: &Path) -> std::io::Result<()> {
        if let Ok(meta) = fs::metadata(path) {
            if meta.permissions().readonly() {
                let mut perms = meta.permissions();
                perms.set_readonly(false);
                fs::set_permissions(path, perms)?;
            }
        }
        Ok(())
    }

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
                    if !files_equal_streaming(src, dst).unwrap_or(false) {
                        let _ = Self::clear_readonly_if_set(dst);
                        if fs::copy(src, dst).is_ok() {
                            let _ = Self::clear_readonly_if_set(dst);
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
                        let backup_dst = backup_dir.join(file_name);
                        if fs::copy(&src_file, &backup_dst).is_ok() {
                            let _ = Self::clear_readonly_if_set(&backup_dst);
                        }
                    }
                }
                if families_dir.exists() {
                    let bs_json = families_dir.join("BuilderSans.json");
                    if bs_json.exists() {
                        let backup_dst = backup_families.join("BuilderSans.json");
                        if fs::copy(&bs_json, &backup_dst).is_ok() {
                            let _ = Self::clear_readonly_if_set(&backup_dst);
                        }
                    }
                    let ssp_json = families_dir.join("SourceSansPro.json");
                    if ssp_json.exists() {
                        let backup_dst = backup_families.join("SourceSansPro.json");
                        if fs::copy(&ssp_json, &backup_dst).is_ok() {
                            let _ = Self::clear_readonly_if_set(&backup_dst);
                        }
                    }
                }
            }

            // 2. Overwrite target font files only when length/bytes differ (eliminates 9x Defender-scanned writes on hot launches)
            for file_name in Self::TARGET_FONT_FILES {
                let dst_path = fonts_dir.join(file_name);
                if !files_equal_streaming(&font_source, &dst_path).unwrap_or(false) {
                    let _ = Self::clear_readonly_if_set(&dst_path);
                    if fs::copy(&font_source, &dst_path).is_ok() {
                        let _ = Self::clear_readonly_if_set(&dst_path);
                    }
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
            if file_equals_slice_streaming(path, data).unwrap_or(false) {
                return Ok(());
            }
            if let Ok(meta) = fs::metadata(path) {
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
            if files_equal_streaming(src, dst).unwrap_or(false) {
                return Ok(());
            }
            if let Ok(dst_meta) = fs::metadata(dst) {
                if dst_meta.permissions().readonly() {
                    let mut perms = dst_meta.permissions();
                    perms.set_readonly(false);
                    let _ = fs::set_permissions(dst, perms);
                }
            }
            match fs::copy(src, dst) {
                Ok(_) => {
                    let _ = Self::clear_readonly_if_set(dst);
                    Ok(())
                }
                Err(_) => {
                    let old_tmp = dst.with_extension("ogg.old");
                    let _ = fs::remove_file(&old_tmp);
                    let _ = fs::rename(dst, &old_tmp);
                    let res = fs::copy(src, dst).map(|_| ());
                    if res.is_ok() {
                        let _ = Self::clear_readonly_if_set(dst);
                    }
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
                && !file_equals_slice_streaming(&ouch_target, Self::SOUND_MINECRAFT_HURT)
                    .unwrap_or(false)
                && !file_equals_slice_streaming(&ouch_target, Self::SOUND_CLASSIC_OOF)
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
                && !file_equals_slice_streaming(&oof_target, Self::SOUND_MINECRAFT_HURT)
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

    #[allow(dead_code)]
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

    /// Generates raw RGBA pixels `(width, height, rgba_bytes)` for built-in cursor presets.
    /// `Classic2006` decodes the authentic 80x80 2006 Roblox arrow PNG (`ArrowCursor.png`);
    /// `Crosshair` renders a crisp 64x64 reticle centered at `(32, 32)`.
    pub fn generate_builtin_cursor_rgba(theme: &CursorTheme) -> Option<(u32, u32, Vec<u8>)> {
        const SIZE: usize = 64;

        match theme {
            CursorTheme::Classic2006 => {
                Self::decode_png_rgba(crate::assets::CURSOR_2006_ARROW_PNG).ok()
            }
            CursorTheme::Classic2013 => {
                Self::decode_png_rgba(crate::assets::CURSOR_2013_ARROW_PNG).ok()
            }
            CursorTheme::Classic2013HighContrast => {
                Self::decode_png_rgba(crate::assets::CURSOR_2013_HC_ARROW_PNG).ok()
            }
            CursorTheme::Crosshair => {
                let mut buf = vec![0u8; SIZE * SIZE * 4];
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

    /// Generates RGBA PNG bytes for built-in cursor presets.
    pub fn generate_builtin_cursor_png(theme: &CursorTheme) -> Option<Vec<u8>> {
        match theme {
            CursorTheme::Classic2006 => return Some(crate::assets::CURSOR_2006_ARROW_PNG.to_vec()),
            CursorTheme::Classic2013 => return Some(crate::assets::CURSOR_2013_ARROW_PNG.to_vec()),
            CursorTheme::Classic2013HighContrast => {
                return Some(crate::assets::CURSOR_2013_HC_ARROW_PNG.to_vec());
            }
            _ => {}
        }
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
    #[allow(dead_code)]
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

    /// Loads full decoded cursor frames for a single `CursorSlotConfig` (static or animated
    /// `.cur`/`.ani`/`.gif`/`.ico`/`.png`/`.webp`/`.jpg`) along with a human-readable source label.
    pub fn load_cursor_asset_for_slot(
        slot: &CursorSlotConfig,
    ) -> Result<(crate::mods::cursor_decoder::DecodedCursorAsset, String), String> {
        let path = slot.resolve_path().ok_or_else(|| {
            "No custom cursor file (.cur, .ani, .gif, .png, .ico) selected for this slot yet."
                .to_string()
        })?;
        let bytes =
            fs::read(&path).map_err(|e| format!("Could not read cursor file: {}", e))?;
        let asset = crate::mods::cursor_decoder::decode_cursor_asset_bytes(&bytes)?;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("CustomCursor");
        let label = if asset.is_animated {
            format!(
                "Custom {} ({} frames): {}",
                asset.format_label,
                asset.frames.len(),
                name
            )
        } else {
            format!("Custom File: {}", name)
        };
        Ok((asset, label))
    }

    /// Loads full decoded cursor frames for a specific `CursorRole` (supporting both saved
    /// multi-state custom cursor themes and legacy single-file / built-in cursor presets).
    pub fn load_cursor_asset_for_preview_role(
        config: &AppConfig,
        role: CursorRole,
    ) -> Result<(crate::mods::cursor_decoder::DecodedCursorAsset, String), String> {
        use crate::mods::cursor_decoder::{DecodedCursorAsset, DecodedCursorFrame};

        match config.cursor_theme {
            CursorTheme::Classic2006 => {
                let (w, h, rgba) = Self::generate_builtin_cursor_rgba(&CursorTheme::Classic2006)
                    .ok_or_else(|| "Failed to decode authentic Classic 2006 cursor".to_string())?;
                Ok((
                    DecodedCursorAsset {
                        format_label: "PNG",
                        frames: vec![DecodedCursorFrame {
                            width: w,
                            height: h,
                            rgba,
                            delay_ms: 0,
                            native_hotspot: None,
                        }],
                        is_animated: false,
                    },
                    "Classic 2006 Authentic Roblox Cursor".to_string(),
                ))
            }
            CursorTheme::Classic2013 => {
                let (w, h, rgba) = Self::generate_builtin_cursor_rgba(&CursorTheme::Classic2013)
                    .ok_or_else(|| "Failed to decode authentic Classic 2013-2021 cursor".to_string())?;
                Ok((
                    DecodedCursorAsset {
                        format_label: "PNG",
                        frames: vec![DecodedCursorFrame {
                            width: w,
                            height: h,
                            rgba,
                            delay_ms: 0,
                            native_hotspot: None,
                        }],
                        is_animated: false,
                    },
                    "Classic 2013-2021 Angular Roblox Cursor".to_string(),
                ))
            }
            CursorTheme::Classic2013HighContrast => {
                let (w, h, rgba) =
                    Self::generate_builtin_cursor_rgba(&CursorTheme::Classic2013HighContrast)
                        .ok_or_else(|| {
                            "Failed to decode authentic Legacy High-Contrast cursor".to_string()
                        })?;
                Ok((
                    DecodedCursorAsset {
                        format_label: "PNG",
                        frames: vec![DecodedCursorFrame {
                            width: w,
                            height: h,
                            rgba,
                            delay_ms: 0,
                            native_hotspot: None,
                        }],
                        is_animated: false,
                    },
                    "Legacy High-Contrast Angular Roblox Cursor".to_string(),
                ))
            }
            CursorTheme::Crosshair => {
                let (w, h, rgba) = Self::generate_builtin_cursor_rgba(&CursorTheme::Crosshair)
                    .ok_or_else(|| "Failed to build Crosshair preview".to_string())?;
                Ok((
                    DecodedCursorAsset {
                        format_label: "PNG",
                        frames: vec![DecodedCursorFrame {
                            width: w,
                            height: h,
                            rgba,
                            delay_ms: 0,
                            native_hotspot: None,
                        }],
                        is_animated: false,
                    },
                    "Precision Cyan Crosshair Built-in".to_string(),
                ))
            }
            CursorTheme::Custom => {
                let slot = config.effective_cursor_slot(role).ok_or_else(|| {
                    format!(
                        "No custom cursor file assigned to the {} slot yet.",
                        role.label()
                    )
                })?;
                Self::load_cursor_asset_for_slot(&slot)
            }
            CursorTheme::Default => {
                if !crate::launcher::gpu_driver::is_test_harness_active() {
                    if let Some((_, ver_dir)) =
                        crate::launcher::updater::RobloxUpdater::resolve_player_version_for_launch(
                            config,
                        )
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
                                        if w > 4 && h > 4 {
                                            return Ok((
                                                DecodedCursorAsset {
                                                    format_label: "PNG",
                                                    frames: vec![DecodedCursorFrame {
                                                        width: w,
                                                        height: h,
                                                        rgba,
                                                        delay_ms: 0,
                                                        native_hotspot: None,
                                                    }],
                                                    is_animated: false,
                                                },
                                                "Vanilla Roblox Default (ArrowCursor.png)"
                                                    .to_string(),
                                            ));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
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
                Ok((
                    DecodedCursorAsset {
                        format_label: "PNG",
                        frames: vec![DecodedCursorFrame {
                            width: w,
                            height: h,
                            rgba,
                            delay_ms: 0,
                            native_hotspot: None,
                        }],
                        is_animated: false,
                    },
                    "Vanilla Roblox Default (Preview)".to_string(),
                ))
            }
        }
    }

    /// Loads full decoded cursor frames (static or animated `.cur`/`.ani`/`.gif`/`.ico`/`.png`/`.webp`/`.jpg`)
    /// for the primary (`Normal`) role along with a human-readable source label.
    pub fn load_cursor_asset_for_preview(
        config: &AppConfig,
    ) -> Result<(crate::mods::cursor_decoder::DecodedCursorAsset, String), String> {
        Self::load_cursor_asset_for_preview_role(config, CursorRole::Normal)
    }

    /// Loads RGBA preview pixels `(width, height, rgba, source_label)` for the active cursor theme.
    #[allow(dead_code)]
    pub fn load_cursor_preview_rgba(
        config: &AppConfig,
    ) -> Result<(u32, u32, Vec<u8>, String), String> {
        let (asset, label) = Self::load_cursor_asset_for_preview(config)?;
        let frame_idx = config
            .effective_cursor_slot(CursorRole::Normal)
            .map(|s| s.frame_index)
            .unwrap_or(config.custom_cursor_frame_index);
        let frame = asset
            .frame_at(frame_idx)
            .ok_or_else(|| "Decoded cursor contained zero frames.".to_string())?;
        Ok((frame.width, frame.height, frame.rgba.clone(), label))
    }

    /// Generates a valid 1x1 fully transparent RGBA PNG used to hide Roblox's
    /// frame-rate-bound software cursor when the Monitor-Hz Cursor Overlay is active.
    pub fn transparent_1x1_cursor_png() -> Vec<u8> {
        static CACHE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
        CACHE
            .get_or_init(|| {
                let img = image::RgbaImage::from_pixel(1, 1, image::Rgba([0, 0, 0, 0]));
                let mut out = std::io::Cursor::new(Vec::new());
                let _ = img.write_to(&mut out, image::ImageFormat::Png);
                out.into_inner()
            })
            .clone()
    }

    /// Generates a visually invisible (`A = 2` -> 0.78% alpha) 4x4 uniform RGBA role-tag PNG for
    /// zero-injection Win32 `HCURSOR` state detection (`Hover`, `Grab`, `IBeam`, `ShiftLock`).
    /// `Normal` keeps the standard 1x1 `[0, 0, 0, 0]` transparent PNG.
    /// `A = 2` with `{0, 255}` channel bits survives every Win32 premultiplication formula and DPI scale.
    pub fn role_tag_cursor_png(role: CursorRole) -> Vec<u8> {
        if role == CursorRole::Normal {
            return Self::transparent_1x1_cursor_png();
        }
        static CACHE: std::sync::OnceLock<[Vec<u8>; 4]> = std::sync::OnceLock::new();
        let table = CACHE.get_or_init(|| {
            let make = |rgba: [u8; 4]| -> Vec<u8> {
                let img = image::RgbaImage::from_pixel(4, 4, image::Rgba(rgba));
                let mut out = std::io::Cursor::new(Vec::new());
                let _ = img.write_to(&mut out, image::ImageFormat::Png);
                out.into_inner()
            };
            [
                make([0, 255, 0, 2]),   // Hover (bitmask 0b010)
                make([0, 0, 255, 2]),   // Grab (bitmask 0b001)
                make([255, 255, 0, 2]), // IBeam (bitmask 0b110)
                make([0, 255, 255, 2]), // ShiftLock (bitmask 0b011)
            ]
        });
        match role {
            CursorRole::Normal => Self::transparent_1x1_cursor_png(),
            CursorRole::Hover => table[0].clone(),
            CursorRole::Grab => table[1].clone(),
            CursorRole::IBeam => table[2].clone(),
            CursorRole::ShiftLock => table[3].clone(),
        }
    }

    /// Returns true when a single cursor slot resolves to a multi-frame `.ani` or `.gif` file.
    /// Uses header-only scanning without decoding frame bitmaps (`.png`/`.cur`/`.ico` return `false` immediately).
    pub fn is_slot_animated(slot: &CursorSlotConfig) -> bool {
        let Some(path) = slot.resolve_path() else {
            return false;
        };
        let Ok(mut file) = fs::File::open(&path) else {
            return false;
        };
        let mut header = [0u8; 12];
        let mut got = 0usize;
        while got < header.len() {
            match file.read(&mut header[got..]) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return false,
            }
        }

        if got >= 12 && &header[0..4] == b"RIFF" && &header[8..12] == b"ACON" {
            return crate::mods::cursor_decoder::ani_has_multiple_frames_reader(&mut file);
        }
        if got >= 6 && (&header[0..6] == b"GIF89a" || &header[0..6] == b"GIF87a") {
            if file.seek(SeekFrom::Start(0)).is_err() {
                return false;
            }
            let reader = BufReader::with_capacity(8 * 1024, file);
            return crate::mods::cursor_decoder::count_gif_frames_capped(reader, 2)
                .map_or(false, |n| n > 1);
        }
        false
    }

    /// Returns true when ANY configured custom cursor slot (across single-file or saved multi-state
    /// cursor theme roles) decodes as a multi-frame animated `.ani` or `.gif`.
    pub fn is_animated_custom_cursor(config: &AppConfig) -> bool {
        if config.cursor_theme != CursorTheme::Custom {
            return false;
        }
        CursorRole::ALL.iter().any(|&role| {
            config
                .effective_cursor_slot(role)
                .as_ref()
                .map_or(false, Self::is_slot_animated)
        })
    }

    /// Returns true when OxideStrap's external Win32 cursor overlay should render the cursor
    /// (and blank/tag Roblox's on-disk cursor PNGs so they never ghost behind the live overlay).
    pub fn should_use_cursor_overlay(config: &AppConfig, is_studio: bool) -> bool {
        if is_studio && config.monitor_hz_cursor_overlay {
            return true;
        }
        Self::is_animated_custom_cursor(config)
    }

    /// All Roblox texture targets grouped by `CursorRole`: `(role, rel_path_from_textures, backup_name, create_if_missing)`.
    const ROLE_CURSOR_TARGETS: [(CursorRole, &'static str, &'static str, bool); 10] = [
        (
            CursorRole::Normal,
            "Cursors/KeyboardMouse/ArrowCursor.png",
            "ArrowCursor.png",
            false,
        ),
        (
            CursorRole::Normal,
            "Cursors/KeyboardMouse/ArrowFarCursor.png",
            "ArrowFarCursor.png",
            false,
        ),
        (
            CursorRole::Hover,
            "DragCursor.png",
            "extra_DragCursor.png",
            true,
        ),
        (
            CursorRole::Hover,
            "Cursors/DragDetector/HoverCursor.png",
            "extra_DragDetector_HoverCursor.png",
            false,
        ),
        (
            CursorRole::Hover,
            "advCursor-openedHand.png",
            "extra_advCursor-openedHand.png",
            false,
        ),
        (
            CursorRole::Grab,
            "Cursors/DragDetector/ActivatedCursor.png",
            "extra_DragDetector_ActivatedCursor.png",
            false,
        ),
        (
            CursorRole::Grab,
            "advClosed-hand.png",
            "extra_advClosed-hand.png",
            false,
        ),
        (
            CursorRole::IBeam,
            "Cursors/KeyboardMouse/IBeamCursor.png",
            "extra_KeyboardMouse_IBeamCursor.png",
            false,
        ),
        (
            CursorRole::IBeam,
            "IBeamCursor.png",
            "extra_IBeamCursor.png",
            false,
        ),
        (
            CursorRole::ShiftLock,
            "MouseLockedCursor.png",
            "extra_MouseLockedCursor.png",
            false,
        ),
    ];

    /// Backs up a single Roblox cursor file once (or records a `.created_` marker) and writes `payload`.
    fn write_role_cursor_target(
        textures_dir: &Path,
        backup_dir: &Path,
        rel_path: &str,
        bak_name: &str,
        create_if_missing: bool,
        payload: &[u8],
    ) {
        let target = textures_dir.join(rel_path);
        let bak = backup_dir.join(bak_name);
        let created_marker = backup_dir.join(format!(".created_{}", bak_name));
        if target.is_file() {
            let _ = fs::create_dir_all(backup_dir);
            if !bak.exists() && !created_marker.exists() {
                if fs::copy(&target, &bak).is_ok() {
                    let _ = Self::clear_readonly_if_set(&bak);
                }
            }
            if !file_equals_slice_streaming(&target, payload).unwrap_or(false) {
                let _ = Self::clear_readonly_if_set(&target);
                let _ = fs::write(&target, payload);
            }
        } else if create_if_missing {
            let _ = fs::create_dir_all(backup_dir);
            if !bak.exists() && !created_marker.exists() {
                let _ = fs::write(&created_marker, b"1");
            }
            if let Some(parent) = target.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if !file_equals_slice_streaming(&target, payload).unwrap_or(false) {
                let _ = Self::clear_readonly_if_set(&target);
                let _ = fs::write(&target, payload);
            }
        }
    }

    /// Restores a single Roblox cursor file from `.backup_cursors/` or removes it if we created it.
    fn restore_role_cursor_target(
        textures_dir: &Path,
        backup_dir: &Path,
        rel_path: &str,
        bak_name: &str,
    ) {
        if !backup_dir.exists() {
            return;
        }
        let target = textures_dir.join(rel_path);
        let bak = backup_dir.join(bak_name);
        let created_marker = backup_dir.join(format!(".created_{}", bak_name));
        if bak.is_file() {
            let _ = Self::clear_readonly_if_set(&target);
            if fs::copy(&bak, &target).is_ok() {
                let _ = Self::clear_readonly_if_set(&target);
            }
        } else if created_marker.is_file() {
            if target.is_file() {
                let _ = Self::clear_readonly_if_set(&target);
                let _ = fs::remove_file(&target);
            }
            let _ = fs::remove_file(&created_marker);
        }
    }

    fn apply_payload_to_role(
        textures_dir: &Path,
        backup_dir: &Path,
        role: CursorRole,
        payload: Option<&[u8]>,
    ) {
        for (target_role, rel_path, bak_name, create_if_missing) in Self::ROLE_CURSOR_TARGETS {
            if target_role != role {
                continue;
            }
            if let Some(bytes) = payload {
                Self::write_role_cursor_target(
                    textures_dir,
                    backup_dir,
                    rel_path,
                    bak_name,
                    create_if_missing,
                    bytes,
                );
            } else {
                Self::restore_role_cursor_target(textures_dir, backup_dir, rel_path, bak_name);
            }
        }
    }

    fn bake_static_slot_png(slot: &CursorSlotConfig) -> Option<Vec<u8>> {
        let path = slot.resolve_path()?;
        let bytes = fs::read(&path).ok()?;
        let asset = crate::mods::cursor_decoder::decode_cursor_asset_bytes(&bytes).ok()?;
        let frame = asset.frame_at(slot.frame_index)?;
        let (_, baked_png) = crate::mods::cursor_decoder::bake_roblox_centered_cursor_png(
            frame,
            slot.hotspot_mode,
            slot.hotspot_x,
            slot.hotspot_y,
            slot.size_px,
        )
        .ok()?;
        Some(baked_png)
    }

    pub fn apply_cursor_theme(version_dir: &Path, config: &AppConfig) -> std::io::Result<()> {
        let textures_dir = version_dir.join("content").join("textures");
        let cursors_dir = textures_dir.join("Cursors").join("KeyboardMouse");
        if !cursors_dir.exists() {
            return Ok(());
        }
        let backup_dir = cursors_dir.join(".backup_cursors");
        let is_studio_dir = version_dir.join("RobloxStudioBeta.exe").exists();

        // External Win32 Cursor Overlay (Studio Monitor-Hz mode OR animated .ani/.gif in any role):
        // Write 1x1 transparent PNG for Normal (and unconfigured Hover/Grab so Roblox's default
        // hand never conflicts), 4x4 A=2 role-tag PNGs for configured Hover/Grab/IBeam/ShiftLock
        // slots so the Win32 overlay switches sprites live, and restore vanilla for unconfigured
        // IBeam/ShiftLock slots so native text & vanilla ShiftLock stay crisp.
        if Self::should_use_cursor_overlay(config, is_studio_dir) {
            let blank = Self::transparent_1x1_cursor_png();
            if !blank.is_empty() {
                let normal_uses_overlay = config.cursor_theme != CursorTheme::Custom
                    || (is_studio_dir && config.monitor_hz_cursor_overlay)
                    || config
                        .effective_cursor_slot(CursorRole::Normal)
                        .and_then(|s| s.resolve_path())
                        .is_some();
                if normal_uses_overlay {
                    Self::apply_payload_to_role(
                        &textures_dir,
                        &backup_dir,
                        CursorRole::Normal,
                        Some(&blank),
                    );
                } else {
                    Self::apply_payload_to_role(
                        &textures_dir,
                        &backup_dir,
                        CursorRole::Normal,
                        None,
                    );
                }

                for role in [
                    CursorRole::Hover,
                    CursorRole::Grab,
                    CursorRole::IBeam,
                    CursorRole::ShiftLock,
                ] {
                    let slot_valid = config
                        .effective_cursor_slot(role)
                        .and_then(|s| s.resolve_path())
                        .is_some();
                    if slot_valid {
                        let tag_png = Self::role_tag_cursor_png(role);
                        Self::apply_payload_to_role(
                            &textures_dir,
                            &backup_dir,
                            role,
                            Some(&tag_png),
                        );
                    } else if normal_uses_overlay
                        && matches!(role, CursorRole::Hover | CursorRole::Grab)
                    {
                        // Blank unconfigured ClickDetector/DragDetector hover cursors when Normal
                        // is rendered by the overlay so Roblox's vanilla hand never ghosts on top.
                        Self::apply_payload_to_role(
                            &textures_dir,
                            &backup_dir,
                            role,
                            Some(&blank),
                        );
                    } else {
                        Self::apply_payload_to_role(&textures_dir, &backup_dir, role, None);
                    }
                }
                return Ok(());
            }
        }

        // Static / Vanilla mode:
        if config.cursor_theme == CursorTheme::Default {
            for role in CursorRole::ALL {
                Self::apply_payload_to_role(&textures_dir, &backup_dir, role, None);
            }
            return Ok(());
        }

        match config.cursor_theme {
            CursorTheme::Classic2006 => {
                Self::write_role_cursor_target(
                    &textures_dir,
                    &backup_dir,
                    "Cursors/KeyboardMouse/ArrowCursor.png",
                    "ArrowCursor.png",
                    false,
                    crate::assets::CURSOR_2006_ARROW_PNG,
                );
                Self::write_role_cursor_target(
                    &textures_dir,
                    &backup_dir,
                    "Cursors/KeyboardMouse/ArrowFarCursor.png",
                    "ArrowFarCursor.png",
                    false,
                    crate::assets::CURSOR_2006_ARROW_FAR_PNG,
                );
                for role in [
                    CursorRole::Hover,
                    CursorRole::Grab,
                    CursorRole::IBeam,
                    CursorRole::ShiftLock,
                ] {
                    Self::apply_payload_to_role(&textures_dir, &backup_dir, role, None);
                }
            }
            CursorTheme::Classic2013 => {
                Self::write_role_cursor_target(
                    &textures_dir,
                    &backup_dir,
                    "Cursors/KeyboardMouse/ArrowCursor.png",
                    "ArrowCursor.png",
                    false,
                    crate::assets::CURSOR_2013_ARROW_PNG,
                );
                Self::write_role_cursor_target(
                    &textures_dir,
                    &backup_dir,
                    "Cursors/KeyboardMouse/ArrowFarCursor.png",
                    "ArrowFarCursor.png",
                    false,
                    crate::assets::CURSOR_2013_ARROW_FAR_PNG,
                );
                for role in [
                    CursorRole::Hover,
                    CursorRole::Grab,
                    CursorRole::IBeam,
                    CursorRole::ShiftLock,
                ] {
                    Self::apply_payload_to_role(&textures_dir, &backup_dir, role, None);
                }
            }
            CursorTheme::Classic2013HighContrast => {
                Self::write_role_cursor_target(
                    &textures_dir,
                    &backup_dir,
                    "Cursors/KeyboardMouse/ArrowCursor.png",
                    "ArrowCursor.png",
                    false,
                    crate::assets::CURSOR_2013_HC_ARROW_PNG,
                );
                Self::write_role_cursor_target(
                    &textures_dir,
                    &backup_dir,
                    "Cursors/KeyboardMouse/ArrowFarCursor.png",
                    "ArrowFarCursor.png",
                    false,
                    crate::assets::CURSOR_2013_HC_ARROW_FAR_PNG,
                );
                for role in [
                    CursorRole::Hover,
                    CursorRole::Grab,
                    CursorRole::IBeam,
                    CursorRole::ShiftLock,
                ] {
                    Self::apply_payload_to_role(&textures_dir, &backup_dir, role, None);
                }
            }
            CursorTheme::Crosshair => {
                let payload = Self::generate_builtin_cursor_png(&CursorTheme::Crosshair);
                Self::apply_payload_to_role(
                    &textures_dir,
                    &backup_dir,
                    CursorRole::Normal,
                    payload.as_deref(),
                );
                for role in [
                    CursorRole::Hover,
                    CursorRole::Grab,
                    CursorRole::IBeam,
                    CursorRole::ShiftLock,
                ] {
                    Self::apply_payload_to_role(&textures_dir, &backup_dir, role, None);
                }
            }
            CursorTheme::Custom => {
                for role in CursorRole::ALL {
                    let baked = config
                        .effective_cursor_slot(role)
                        .as_ref()
                        .and_then(Self::bake_static_slot_png);
                    Self::apply_payload_to_role(
                        &textures_dir,
                        &backup_dir,
                        role,
                        baked.as_deref(),
                    );
                }
            }
            CursorTheme::Default => {}
        }
        Ok(())
    }

    /// Synchronizes cursor theme & overlay transparent PNGs for a single Studio directory.
    /// Applies custom/animated cursors or Monitor-Hz overlay to Studio even when `apply_mods_to_studio`
    /// is false, and restores Studio's vanilla cursor backups cleanly when reset to Default + overlay off.
    pub fn sync_studio_cursor_overlay(studio_dir: &Path, config: &AppConfig) -> std::io::Result<()> {
        if config.monitor_hz_cursor_overlay
            || config.apply_mods_to_studio
            || config.cursor_theme != CursorTheme::Default
        {
            Self::apply_cursor_theme(studio_dir, config)
        } else {
            let mut vanilla_cfg = AppConfig::default();
            vanilla_cfg.cursor_theme = CursorTheme::Default;
            vanilla_cfg.monitor_hz_cursor_overlay = false;
            Self::apply_cursor_theme(studio_dir, &vanilla_cfg)
        }
    }

    /// Synchronizes the opt-in Monitor-Hz cursor overlay across all installed Roblox Studio versions.
    pub fn sync_studio_cursor_overlay_to_installed(config: &AppConfig) -> std::io::Result<()> {
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return Ok(());
        }
        for studio_dir in crate::launcher::updater::RobloxUpdater::get_all_installed_studio_dirs() {
            let _ = Self::sync_studio_cursor_overlay(&studio_dir, config);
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

    /// Reconciles `configured_order` against `discovered_names`:
    /// - preserves configured entries matching an on-disk pack (case-insensitively, deduplicated)
    /// - appends newly discovered packs sorted alphabetically (`to_ascii_lowercase`)
    /// Index `0` represents the highest-priority pack.
    pub fn reconcile_mod_pack_order(
        discovered_names: &[String],
        configured_order: &[String],
    ) -> Vec<String> {
        let mut sorted_discovered: Vec<String> = discovered_names.to_vec();
        sorted_discovered.sort_by_key(|n| n.to_ascii_lowercase());

        let mut canonical_by_lower: HashMap<String, String> = HashMap::new();
        for name in &sorted_discovered {
            canonical_by_lower
                .entry(name.to_ascii_lowercase())
                .or_insert_with(|| name.clone());
        }

        let mut result = Vec::with_capacity(sorted_discovered.len());
        let mut seen: HashSet<String> = HashSet::new();

        for cfg_name in configured_order {
            let lower = cfg_name.to_ascii_lowercase();
            if let Some(canonical) = canonical_by_lower.get(&lower) {
                if seen.insert(lower) {
                    result.push(canonical.clone());
                }
            }
        }

        for name in sorted_discovered {
            let lower = name.to_ascii_lowercase();
            if seen.insert(lower) {
                result.push(name);
            }
        }

        result
    }

    pub fn sync_mod_pack_order(config: &mut AppConfig) -> bool {
        Self::sync_mod_pack_order_in(&Paths::mod_packs_dir(), config)
    }

    pub fn sync_mod_pack_order_in(packs_dir: &Path, config: &mut AppConfig) -> bool {
        let mut discovered_names = Vec::new();
        if let Ok(entries) = fs::read_dir(packs_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with('.') {
                    continue;
                }
                discovered_names.push(name);
            }
        }
        let reconciled = Self::reconcile_mod_pack_order(&discovered_names, &config.mod_pack_order);
        if config.mod_pack_order != reconciled {
            config.mod_pack_order = reconciled;
            true
        } else {
            false
        }
    }

    pub fn move_mod_pack(config: &mut AppConfig, pack_name: &str, delta: isize) -> bool {
        Self::move_mod_pack_in(&Paths::mod_packs_dir(), config, pack_name, delta)
    }

    pub fn move_mod_pack_in(
        packs_dir: &Path,
        config: &mut AppConfig,
        pack_name: &str,
        delta: isize,
    ) -> bool {
        Self::sync_mod_pack_order_in(packs_dir, config);
        if delta == 0 || config.mod_pack_order.len() < 2 {
            return false;
        }
        let Some(idx) = config
            .mod_pack_order
            .iter()
            .position(|n| n.eq_ignore_ascii_case(pack_name))
        else {
            return false;
        };
        let len = config.mod_pack_order.len();
        let target = if delta < 0 {
            idx.saturating_sub(delta.unsigned_abs())
        } else {
            idx.saturating_add(delta as usize).min(len - 1)
        };
        if target == idx {
            return false;
        }
        let item = config.mod_pack_order.remove(idx);
        config.mod_pack_order.insert(target, item);
        true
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
                if name.starts_with('.') {
                    continue;
                }
                let enabled = !disabled.contains(&name.to_ascii_lowercase());
                let mut rel_paths = Vec::new();
                let mut total_bytes = 0u64;
                Self::collect_pack_dir_assets(&path, &mut rel_paths, &mut total_bytes);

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

        let discovered_names: Vec<String> = packs.iter().map(|p| p.name.clone()).collect();
        let ordered_names = Self::reconcile_mod_pack_order(&discovered_names, &config.mod_pack_order);
        let rank_by_lower: HashMap<String, usize> = ordered_names
            .into_iter()
            .enumerate()
            .map(|(i, n)| (n.to_ascii_lowercase(), i))
            .collect();
        packs.sort_by_key(|p| {
            rank_by_lower
                .get(&p.name.to_ascii_lowercase())
                .copied()
                .unwrap_or(usize::MAX)
        });

        // Detect file-path conflicts across enabled packs (index 0 = Conflict Winner)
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
            .filter(|n| !crate::backup::BackupManager::is_windows_reserved_name(n))
            .ok_or_else(|| "Enter a valid pack name (letters/numbers).".to_string())?;
        let pack_dir = Paths::mod_packs_dir().join(&sanitized);
        fs::create_dir_all(pack_dir.join("content").join("textures"))
            .map_err(|e| format!("Failed to create mod pack folder: {}", e))?;
        Ok(pack_dir)
    }

    pub fn sanitize_mod_pack_name(raw: &str) -> String {
        crate::profiles::ProfileManager::sanitize_profile_name(raw)
            .filter(|n| !crate::backup::BackupManager::is_windows_reserved_name(n))
            .unwrap_or_else(|| "ImportedPack".to_string())
    }

    fn resolve_unique_pack_dir(packs_dir: &Path, base_name: &str) -> (String, PathBuf) {
        let mut existing_lower: HashSet<String> = HashSet::new();
        if let Ok(entries) = fs::read_dir(packs_dir) {
            for entry in entries.flatten() {
                existing_lower.insert(entry.file_name().to_string_lossy().to_ascii_lowercase());
            }
        }
        if !existing_lower.contains(&base_name.to_ascii_lowercase()) {
            return (base_name.to_string(), packs_dir.join(base_name));
        }
        let mut n = 2usize;
        loop {
            let candidate = format!("{}_{}", base_name, n);
            if !existing_lower.contains(&candidate.to_ascii_lowercase()) {
                return (candidate.clone(), packs_dir.join(candidate));
            }
            n += 1;
        }
    }

    fn is_ignored_pack_junk(rel: &Path) -> bool {
        let mut comps = rel.components();
        if let Some(Component::Normal(first)) = comps.next() {
            if first.to_string_lossy().eq_ignore_ascii_case("__MACOSX") {
                return true;
            }
        }
        let file_name = rel.file_name().and_then(|n| n.to_str()).unwrap_or("");
        file_name.eq_ignore_ascii_case(".DS_Store") || file_name.eq_ignore_ascii_case("Thumbs.db")
    }

    fn is_recognized_content_root(seg: &str) -> bool {
        matches!(
            seg.to_ascii_lowercase().as_str(),
            "content"
                | "textures"
                | "sounds"
                | "fonts"
                | "shaders"
                | "sky"
                | "particles"
                | "models"
                | "scripts"
                | "avatar"
                | "luapackages"
                | "extracontent"
                | "platformcontent"
        )
    }

    /// Normalizes a list of relative file paths for installation into `mods/packs/<Name>/`:
    /// - strips a single common top-level wrapper folder when it is not a recognized Roblox content root
    /// - ensures assets live under `content/...`
    fn normalize_mod_pack_rel_paths<T>(entries: Vec<(T, PathBuf)>) -> Vec<(T, PathBuf)> {
        if entries.is_empty() {
            return entries;
        }

        // Check if every file has >= 2 segments and shares the same first segment (case-insensitive)
        let mut common_first: Option<String> = None;
        let mut can_strip_wrapper = true;
        for (_, rel) in &entries {
            let comps: Vec<_> = rel.components().collect();
            if comps.len() < 2 {
                can_strip_wrapper = false;
                break;
            }
            if let Component::Normal(seg) = comps[0] {
                let seg_str = seg.to_string_lossy().to_string();
                if Self::is_recognized_content_root(&seg_str) {
                    can_strip_wrapper = false;
                    break;
                }
                match &common_first {
                    None => common_first = Some(seg_str),
                    Some(prev) if prev.eq_ignore_ascii_case(&seg_str) => {}
                    _ => {
                        can_strip_wrapper = false;
                        break;
                    }
                }
            } else {
                can_strip_wrapper = false;
                break;
            }
        }

        let stripped: Vec<(T, PathBuf)> = if can_strip_wrapper {
            entries
                .into_iter()
                .map(|(meta, rel)| {
                    let mut comps = rel.components();
                    let first = comps.next();
                    let next_rel = if let Some(Component::Normal(prefix)) = first {
                        rel.strip_prefix(prefix)
                            .map(Path::to_path_buf)
                            .unwrap_or_else(|_| comps.as_path().to_path_buf())
                    } else {
                        rel
                    };
                    (meta, next_rel)
                })
                .collect()
        } else {
            entries
        };

        let any_has_content_root = stripped.iter().any(|(_, rel)| {
            rel.components().next().map_or(false, |c| match c {
                Component::Normal(s) => s.to_string_lossy().eq_ignore_ascii_case("content"),
                _ => false,
            })
        });

        stripped
            .into_iter()
            .map(|(meta, rel)| {
                let norm_rel = if any_has_content_root {
                    let mut comps = rel.components();
                    match comps.next() {
                        Some(Component::Normal(first))
                            if first.to_string_lossy().eq_ignore_ascii_case("content") =>
                        {
                            let mut out = PathBuf::from("content");
                            for c in comps {
                                out.push(c.as_os_str());
                            }
                            out
                        }
                        _ => Path::new("content").join(rel),
                    }
                } else {
                    Path::new("content").join(rel)
                };
                (meta, norm_rel)
            })
            .collect()
    }

    fn collect_pack_dir_assets(pack_dir: &Path, rel_paths: &mut Vec<String>, total_bytes: &mut u64) {
        let content_dir = pack_dir.join("content");
        if content_dir.is_dir() {
            Self::collect_pack_rel_paths(&content_dir, &content_dir, rel_paths, total_bytes);
            if let Ok(entries) = fs::read_dir(pack_dir) {
                for entry in entries.flatten() {
                    let fname = entry.file_name().to_string_lossy().to_string();
                    if fname.starts_with('.')
                        || fname.eq_ignore_ascii_case("content")
                        || fname.eq_ignore_ascii_case("__MACOSX")
                    {
                        continue;
                    }
                    let p = entry.path();
                    if p.is_dir() {
                        Self::collect_pack_rel_paths(pack_dir, &p, rel_paths, total_bytes);
                    } else if p.is_file() && !Self::is_corrupt_placeholder(&p) {
                        *total_bytes = total_bytes
                            .saturating_add(entry.metadata().map(|m| m.len()).unwrap_or(0));
                        if let Ok(rel) = p.strip_prefix(pack_dir) {
                            rel_paths.push(rel.to_string_lossy().replace('\\', "/"));
                        }
                    }
                }
            }
        } else {
            Self::collect_pack_rel_paths(pack_dir, pack_dir, rel_paths, total_bytes);
        }
        rel_paths.sort();
        rel_paths.dedup();
    }

    fn build_single_pack_info(name: &str, pack_dir: &Path) -> ModPackInfo {
        let mut rel_paths = Vec::new();
        let mut total_bytes = 0u64;
        Self::collect_pack_dir_assets(pack_dir, &mut rel_paths, &mut total_bytes);
        ModPackInfo {
            name: name.to_string(),
            path: pack_dir.to_path_buf(),
            enabled: true,
            file_count: rel_paths.len(),
            total_bytes,
            rel_paths,
        }
    }

    /// Imports a `.zip` mod pack into `Paths::mod_packs_dir()` with strict Zip-Slip, symlink,
    /// Windows reserved-name, binary, and size-bomb validation plus root/`content/` normalization.
    pub fn import_mod_pack_from_zip(zip_path: &Path) -> Result<ModPackInfo, String> {
        Self::import_mod_pack_from_zip_in(&Paths::mod_packs_dir(), zip_path)
    }

    pub fn import_mod_pack_from_zip_in(
        packs_dir: &Path,
        zip_path: &Path,
    ) -> Result<ModPackInfo, String> {
        if !zip_path.is_file() {
            return Err(format!("Mod pack archive not found: {}", zip_path.display()));
        }

        let file = fs::File::open(zip_path)
            .map_err(|e| format!("Failed to open zip archive '{}': {}", zip_path.display(), e))?;
        let mut archive = zip::ZipArchive::new(BufReader::with_capacity(STREAM_IO_BUF_SIZE, file))
            .map_err(|e| format!("Invalid zip archive '{}': {}", zip_path.display(), e))?;

        if archive.len() > MAX_PACK_ENTRIES {
            return Err(format!(
                "Mod pack archive exceeds maximum entry count ({}).",
                MAX_PACK_ENTRIES
            ));
        }

        // Phase 1: Validate every entry with ZERO disk writes
        let mut declared_total: u64 = 0;
        let mut file_entries: Vec<(usize, PathBuf)> = Vec::new();
        for i in 0..archive.len() {
            let entry = archive
                .by_index(i)
                .map_err(|e| format!("Failed to inspect zip entry {}: {}", i, e))?;
            let raw_name = entry.name().to_string();
            let unix_mode = entry.unix_mode();
            let entry_size = entry.size();
            let is_dir = entry.is_dir();
            let enclosed = entry.enclosed_name().map(|p| p.to_path_buf());

            if entry_size > MAX_PACK_ENTRY_BYTES {
                return Err(format!(
                    "Archive entry '{}' exceeds maximum single-file size.",
                    raw_name
                ));
            }
            declared_total = declared_total.saturating_add(entry_size);
            if declared_total > MAX_PACK_TOTAL_BYTES {
                return Err(
                    "Mod pack archive exceeds maximum uncompressed size limit (512 MB)."
                        .to_string(),
                );
            }

            let validated_rel = crate::backup::BackupManager::validate_zip_entry_basics(
                &raw_name,
                unix_mode,
                enclosed.as_deref(),
            )?;

            if !is_dir && !Self::is_ignored_pack_junk(&validated_rel) {
                file_entries.push((i, validated_rel));
            }
        }

        if file_entries.is_empty() {
            return Err("Mod pack zip archive contains no importable asset files.".to_string());
        }

        let normalized_entries = Self::normalize_mod_pack_rel_paths(file_entries);

        fs::create_dir_all(packs_dir)
            .map_err(|e| format!("Failed to create mod packs directory: {}", e))?;

        let seq = PACK_STAGING_SEQ.fetch_add(1, Ordering::Relaxed);
        let mut staging_guard = PackStagingGuard::new(packs_dir.join(format!(
            ".import_staging_{}_{}",
            std::process::id(),
            seq
        )))
        .map_err(|e| format!("Failed to create mod pack staging directory: {}", e))?;
        let staging_dir = staging_guard.path.clone();

        // Phase 2: Bounded streaming extraction into staging_dir (constant 64 KB buffer)
        let mut extracted_total: u64 = 0;
        let mut copy_buf = vec![0u8; STREAM_IO_BUF_SIZE];
        for (idx, norm_rel) in normalized_entries {
            let mut entry = archive
                .by_index(idx)
                .map_err(|e| format!("Failed to read zip entry {}: {}", idx, e))?;
            let out_path = staging_dir.join(&norm_rel);
            if !out_path.starts_with(&staging_dir) {
                return Err(format!("Path traversal blocked for entry {:?}", norm_rel));
            }
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create pack directory {:?}: {}", parent, e))?;
            }
            extract_zip_entry_streaming_bounded(
                &mut entry,
                &out_path,
                &norm_rel,
                &mut copy_buf,
                MAX_PACK_ENTRY_BYTES,
                MAX_PACK_TOTAL_BYTES,
                &mut extracted_total,
            )?;
        }

        let _ = fs::create_dir_all(staging_dir.join("content"));

        let raw_stem = zip_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("ImportedPack");
        let base_name = Self::sanitize_mod_pack_name(raw_stem);
        let (final_name, final_dir) = Self::resolve_unique_pack_dir(packs_dir, &base_name);

        fs::rename(&staging_dir, &final_dir)
            .map_err(|e| format!("Failed to finalize mod pack '{}': {}", final_name, e))?;
        staging_guard.disarm();

        Ok(Self::build_single_pack_info(&final_name, &final_dir))
    }

    pub fn import_mod_pack_from_dir(src_dir: &Path) -> Result<ModPackInfo, String> {
        Self::import_mod_pack_from_dir_in(&Paths::mod_packs_dir(), src_dir)
    }

    pub fn import_mod_pack_from_dir_in(
        packs_dir: &Path,
        src_dir: &Path,
    ) -> Result<ModPackInfo, String> {
        if !src_dir.is_dir() {
            return Err(format!("Source mod pack folder not found: {}", src_dir.display()));
        }

        let mut collected: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut total_bytes: u64 = 0;
        Self::collect_import_dir_files(src_dir, src_dir, &mut collected, &mut total_bytes)?;
        if collected.is_empty() {
            return Err(format!(
                "Folder '{}' contains no importable mod files.",
                src_dir.display()
            ));
        }

        let has_content_dir = src_dir.join("content").is_dir();
        let normalized_entries: Vec<(PathBuf, PathBuf)> = if has_content_dir {
            collected
                .into_iter()
                .map(|(src_file, rel)| {
                    let mut comps = rel.components();
                    let norm_rel = match comps.next() {
                        Some(Component::Normal(first))
                            if first.to_string_lossy().eq_ignore_ascii_case("content") =>
                        {
                            let mut out = PathBuf::from("content");
                            for c in comps {
                                out.push(c.as_os_str());
                            }
                            out
                        }
                        _ => Path::new("content").join(rel),
                    };
                    (src_file, norm_rel)
                })
                .collect()
        } else {
            Self::normalize_mod_pack_rel_paths(collected)
        };

        fs::create_dir_all(packs_dir)
            .map_err(|e| format!("Failed to create mod packs directory: {}", e))?;

        let seq = PACK_STAGING_SEQ.fetch_add(1, Ordering::Relaxed);
        let mut staging_guard = PackStagingGuard::new(packs_dir.join(format!(
            ".import_staging_{}_{}",
            std::process::id(),
            seq
        )))
        .map_err(|e| format!("Failed to create mod pack staging directory: {}", e))?;
        let staging_dir = staging_guard.path.clone();

        for (src_file, norm_rel) in normalized_entries {
            let out_path = staging_dir.join(&norm_rel);
            if !out_path.starts_with(&staging_dir) {
                return Err(format!("Path traversal blocked for entry {:?}", norm_rel));
            }
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create pack directory {:?}: {}", parent, e))?;
            }
            fs::copy(&src_file, &out_path)
                .map_err(|e| format!("Failed to copy mod file {:?}: {}", src_file, e))?;
            Self::clear_readonly_if_set(&out_path)
                .map_err(|e| format!("Failed to clear read-only attribute on {:?}: {}", out_path, e))?;
        }
        let _ = fs::create_dir_all(staging_dir.join("content"));

        let raw_name = src_dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("ImportedFolderPack");
        let base_name = Self::sanitize_mod_pack_name(raw_name);
        let (final_name, final_dir) = Self::resolve_unique_pack_dir(packs_dir, &base_name);

        fs::rename(&staging_dir, &final_dir)
            .map_err(|e| format!("Failed to finalize mod pack '{}': {}", final_name, e))?;
        staging_guard.disarm();

        Ok(Self::build_single_pack_info(&final_name, &final_dir))
    }

    fn collect_import_dir_files(
        root: &Path,
        cur: &Path,
        out: &mut Vec<(PathBuf, PathBuf)>,
        total_bytes: &mut u64,
    ) -> Result<(), String> {
        let entries = fs::read_dir(cur)
            .map_err(|e| format!("Failed to read directory '{}': {}", cur.display(), e))?;
        for entry in entries.flatten() {
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)
                .map_err(|e| format!("Failed to inspect '{}': {}", path.display(), e))?;
            if meta.file_type().is_symlink() {
                continue;
            }
            let fname = entry.file_name().to_string_lossy().to_string();
            if fname.starts_with('.') {
                continue;
            }
            if meta.is_dir() {
                if fname.eq_ignore_ascii_case("__MACOSX") {
                    continue;
                }
                Self::collect_import_dir_files(root, &path, out, total_bytes)?;
            } else if meta.is_file() {
                let rel = path
                    .strip_prefix(root)
                    .map_err(|_| format!("Invalid relative path for '{}'", path.display()))?;
                if Self::is_ignored_pack_junk(rel) {
                    continue;
                }
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                let validated_rel = crate::backup::BackupManager::validate_archive_subpath(&rel_str)?;
                if out.len() >= MAX_PACK_ENTRIES {
                    return Err(format!(
                        "Mod pack folder exceeds maximum file count ({}).",
                        MAX_PACK_ENTRIES
                    ));
                }
                if meta.len() > MAX_PACK_ENTRY_BYTES {
                    return Err(format!(
                        "File '{}' exceeds maximum single-file size.",
                        path.display()
                    ));
                }
                *total_bytes = total_bytes.saturating_add(meta.len());
                if *total_bytes > MAX_PACK_TOTAL_BYTES {
                    return Err("Mod pack folder exceeds maximum total size (512 MB).".to_string());
                }
                out.push((path, validated_rel));
            }
        }
        Ok(())
    }

    pub fn import_mod_files_as_pack(files: &[PathBuf]) -> Result<ModPackInfo, String> {
        Self::import_mod_files_as_pack_in(&Paths::mod_packs_dir(), files)
    }

    pub fn import_mod_files_as_pack_in(
        packs_dir: &Path,
        files: &[PathBuf],
    ) -> Result<ModPackInfo, String> {
        let mut staged_items: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut total_bytes: u64 = 0;

        for file in files {
            let meta = fs::symlink_metadata(file)
                .map_err(|e| format!("Failed to inspect '{}': {}", file.display(), e))?;
            if meta.file_type().is_symlink() || !meta.is_file() {
                continue;
            }
            if crate::backup::BackupManager::is_blocked_binary_ext(file) {
                return Err(format!(
                    "Executable binary '{}' cannot be imported as a mod asset.",
                    file.display()
                ));
            }
            let fname = file
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| format!("Invalid filename for '{}'", file.display()))?;
            if crate::backup::BackupManager::is_windows_reserved_name(fname) {
                return Err(format!("Reserved Windows filename blocked: '{}'", fname));
            }
            if meta.len() > MAX_PACK_ENTRY_BYTES {
                return Err(format!("File '{}' exceeds maximum single-file size.", fname));
            }
            total_bytes = total_bytes.saturating_add(meta.len());
            if total_bytes > MAX_PACK_TOTAL_BYTES {
                return Err("Dropped files exceed maximum pack size limit (512 MB).".to_string());
            }

            let ext = file
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let rel_dest = match ext.as_str() {
                "ogg" | "mp3" | "wav" => PathBuf::from("content").join("sounds").join(fname),
                "ttf" | "otf" => PathBuf::from("content").join("fonts").join(fname),
                "png" | "jpg" | "jpeg" | "dds" | "tga" | "bmp" => {
                    PathBuf::from("content").join("textures").join(fname)
                }
                _ => PathBuf::from("content").join(fname),
            };
            staged_items.push((file.clone(), rel_dest));
        }

        if staged_items.is_empty() {
            return Err("No valid asset files were provided to import.".to_string());
        }

        fs::create_dir_all(packs_dir)
            .map_err(|e| format!("Failed to create mod packs directory: {}", e))?;

        let seq = PACK_STAGING_SEQ.fetch_add(1, Ordering::Relaxed);
        let mut staging_guard = PackStagingGuard::new(packs_dir.join(format!(
            ".import_staging_{}_{}",
            std::process::id(),
            seq
        )))
        .map_err(|e| format!("Failed to create mod pack staging directory: {}", e))?;
        let staging_dir = staging_guard.path.clone();

        for (src, rel_dest) in &staged_items {
            let out_path = staging_dir.join(rel_dest);
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create pack directory {:?}: {}", parent, e))?;
            }
            fs::copy(src, &out_path)
                .map_err(|e| format!("Failed to copy dropped file {:?}: {}", src, e))?;
            Self::clear_readonly_if_set(&out_path)
                .map_err(|e| format!("Failed to clear read-only attribute on {:?}: {}", out_path, e))?;
        }

        let raw_base = if staged_items.len() == 1 {
            staged_items[0]
                .0
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("DroppedModPack")
        } else {
            "DroppedModPack"
        };
        let base_name = Self::sanitize_mod_pack_name(raw_base);
        let (final_name, final_dir) = Self::resolve_unique_pack_dir(packs_dir, &base_name);

        fs::rename(&staging_dir, &final_dir)
            .map_err(|e| format!("Failed to finalize mod pack '{}': {}", final_name, e))?;
        staging_guard.disarm();

        Ok(Self::build_single_pack_info(&final_name, &final_dir))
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

    fn collect_enabled_mod_pack_dirs(
        packs_dir: &Path,
        config: &AppConfig,
    ) -> Vec<(String, PathBuf)> {
        let disabled: HashSet<String> = config
            .disabled_mod_packs
            .iter()
            .map(|n| n.to_ascii_lowercase())
            .collect();
        let mut discovered: Vec<(String, PathBuf)> = Vec::new();
        if let Ok(entries) = fs::read_dir(packs_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with('.') || disabled.contains(&name.to_ascii_lowercase()) {
                    continue;
                }
                discovered.push((name, path));
            }
        }
        let names: Vec<String> = discovered.iter().map(|(n, _)| n.clone()).collect();
        let ordered = Self::reconcile_mod_pack_order(&names, &config.mod_pack_order);
        let rank_by_lower: HashMap<String, usize> = ordered
            .into_iter()
            .enumerate()
            .map(|(i, n)| (n.to_ascii_lowercase(), i))
            .collect();
        discovered.sort_by_key(|(name, _)| {
            rank_by_lower
                .get(&name.to_ascii_lowercase())
                .copied()
                .unwrap_or(usize::MAX)
        });
        discovered
    }

    fn collect_deploy_entries_recursive(
        src: &Path,
        dst: &Path,
        target_content: &Path,
        config: &AppConfig,
        out: &mut Vec<CollectedDeployFile>,
    ) -> std::io::Result<()> {
        if !src.is_dir() {
            if src.is_file()
                && !Self::is_corrupt_placeholder(src)
                && !Self::is_protected_binary_path(dst)
            {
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
                if let Ok(rel) = dst.strip_prefix(target_content) {
                    let rel_str = rel.to_string_lossy().replace('\\', "/");
                    let (size, mtime_secs, mtime_nanos) = match fs::metadata(src) {
                        Ok(meta) => {
                            let (secs, nanos) = meta
                                .modified()
                                .ok()
                                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                                .map(|d| (d.as_secs(), d.subsec_nanos()))
                                .unwrap_or((0, 0));
                            (meta.len(), secs, nanos)
                        }
                        Err(_) => (0, 0, 0),
                    };
                    out.push(CollectedDeployFile {
                        src: src.to_path_buf(),
                        dst: dst.to_path_buf(),
                        rel_str,
                        size,
                        mtime_secs,
                        mtime_nanos,
                    });
                }
            }
            return Ok(());
        }

        let mut dir_entries: Vec<(std::ffi::OsString, PathBuf)> = Vec::new();
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            dir_entries.push((entry.file_name(), entry.path()));
        }
        dir_entries.sort_by(|a, b| a.0.to_string_lossy().cmp(&b.0.to_string_lossy()));

        for (name_os, path) in dir_entries {
            let dest_path = dst.join(&name_os);
            if path.is_dir() {
                Self::collect_deploy_entries_recursive(
                    &path,
                    &dest_path,
                    target_content,
                    config,
                    out,
                )?;
            } else if !Self::is_corrupt_placeholder(&path)
                && !Self::is_protected_binary_path(&dest_path)
            {
                if config.sound_theme != crate::config::SoundTheme::Default {
                    let file_name = name_os.to_str().unwrap_or("");
                    if file_name.eq_ignore_ascii_case("ouch.ogg")
                        || file_name.eq_ignore_ascii_case("oof.ogg")
                        || file_name.eq_ignore_ascii_case("ouch.mp3")
                        || file_name.eq_ignore_ascii_case("death.ogg")
                    {
                        continue;
                    }
                }
                if let Ok(rel) = dest_path.strip_prefix(target_content) {
                    let rel_str = rel.to_string_lossy().replace('\\', "/");
                    let (size, mtime_secs, mtime_nanos) = match fs::metadata(&path) {
                        Ok(meta) => {
                            let (secs, nanos) = meta
                                .modified()
                                .ok()
                                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                                .map(|d| (d.as_secs(), d.subsec_nanos()))
                                .unwrap_or((0, 0));
                            (meta.len(), secs, nanos)
                        }
                        Err(_) => (0, 0, 0),
                    };
                    out.push(CollectedDeployFile {
                        src: path,
                        dst: dest_path,
                        rel_str,
                        size,
                        mtime_secs,
                        mtime_nanos,
                    });
                }
            }
        }
        Ok(())
    }

    fn collect_pack_deploy_entries(
        pack_path: &Path,
        target_content: &Path,
        config: &AppConfig,
    ) -> std::io::Result<Vec<CollectedDeployFile>> {
        let mut files = Vec::new();
        let pack_content = pack_path.join("content");
        if pack_content.is_dir() {
            if let Ok(entries) = fs::read_dir(pack_path) {
                let mut siblings: Vec<(std::ffi::OsString, String, PathBuf)> = entries
                    .flatten()
                    .filter_map(|e| {
                        let fname_os = e.file_name();
                        let fname = fname_os.to_string_lossy().to_string();
                        if fname.starts_with('.')
                            || fname.eq_ignore_ascii_case("content")
                            || fname.eq_ignore_ascii_case("__MACOSX")
                        {
                            None
                        } else {
                            Some((fname_os, fname, e.path()))
                        }
                    })
                    .collect();
                siblings.sort_by(|a, b| a.1.cmp(&b.1));
                for (fname_os, _, sib_path) in siblings {
                    let dst_sub = target_content.join(&fname_os);
                    Self::collect_deploy_entries_recursive(
                        &sib_path,
                        &dst_sub,
                        target_content,
                        config,
                        &mut files,
                    )?;
                }
            }
            Self::collect_deploy_entries_recursive(
                &pack_content,
                target_content,
                target_content,
                config,
                &mut files,
            )?;
        } else {
            Self::collect_deploy_entries_recursive(
                pack_path,
                target_content,
                target_content,
                config,
                &mut files,
            )?;
        }

        // Deduplicate by target relative path (keeping last writer, i.e. content/ over siblings)
        // so parallel copy never races two writes onto the same destination path.
        let mut last_idx_by_lower: HashMap<String, usize> = HashMap::with_capacity(files.len());
        for (idx, f) in files.iter().enumerate() {
            last_idx_by_lower.insert(f.rel_str.to_ascii_lowercase(), idx);
        }
        if last_idx_by_lower.len() < files.len() {
            let mut keep = vec![false; files.len()];
            for idx in last_idx_by_lower.into_values() {
                keep[idx] = true;
            }
            let mut i = 0usize;
            files.retain(|_| {
                let k = keep[i];
                i += 1;
                k
            });
        }
        Ok(files)
    }

    fn compute_active_mods_fingerprint(
        active_packs: &[(String, Vec<CollectedDeployFile>)],
        loose_files: &[CollectedDeployFile],
        config: &AppConfig,
    ) -> String {
        use sha2::{Digest, Sha256};
        use std::fmt::Write;

        let mut hasher = Sha256::new();
        hasher.update(b"oxidestrap-mods-v1\0");
        let sound_filter: u8 = if config.sound_theme != crate::config::SoundTheme::Default {
            1
        } else {
            0
        };
        hasher.update([sound_filter]);

        for (pack_name, files) in active_packs {
            hasher.update(b"P\0");
            hasher.update(pack_name.as_bytes());
            hasher.update(b"\0");
            let mut sorted_refs: Vec<&CollectedDeployFile> = files.iter().collect();
            sorted_refs.sort_by(|a, b| a.rel_str.cmp(&b.rel_str));
            for f in sorted_refs {
                hasher.update(f.rel_str.as_bytes());
                hasher.update(b"\0");
                hasher.update(f.size.to_le_bytes());
                hasher.update(f.mtime_secs.to_le_bytes());
                hasher.update(f.mtime_nanos.to_le_bytes());
            }
        }

        hasher.update(b"L\0");
        let mut sorted_loose: Vec<&CollectedDeployFile> = loose_files.iter().collect();
        sorted_loose.sort_by(|a, b| a.rel_str.cmp(&b.rel_str));
        for f in sorted_loose {
            hasher.update(f.rel_str.as_bytes());
            hasher.update(b"\0");
            hasher.update(f.size.to_le_bytes());
            hasher.update(f.mtime_secs.to_le_bytes());
            hasher.update(f.mtime_nanos.to_le_bytes());
        }

        let digest = hasher.finalize();
        let mut hex = String::with_capacity(64);
        for b in digest {
            let _ = write!(&mut hex, "{:02x}", b);
        }
        hex
    }

    fn is_theme_managed_content_rel(rel_lower: &str, config: &AppConfig) -> bool {
        if config.font_theme != FontTheme::Default {
            if let Some(fname) = rel_lower.strip_prefix("fonts/") {
                if Self::TARGET_FONT_FILES
                    .iter()
                    .any(|f| f.eq_ignore_ascii_case(fname))
                {
                    return true;
                }
            }
        }
        if config.cursor_theme != CursorTheme::Default || config.monitor_hz_cursor_overlay {
            if rel_lower.starts_with("textures/cursors/")
                || rel_lower == "textures/dragcursor.png"
                || rel_lower == "textures/mouselockedcursor.png"
            {
                return true;
            }
        }
        false
    }

    fn verify_deployed_manifest_intact(
        existing: &ModDeployManifest,
        expected_fingerprint: &str,
        expected_sizes_lower: &BTreeMap<String, u64>,
        target_content: &Path,
        vanilla_backup_dir: &Path,
        config: &AppConfig,
    ) -> bool {
        if existing.mod_fingerprint.as_deref() != Some(expected_fingerprint) {
            return false;
        }
        if expected_sizes_lower.is_empty() {
            return existing.overwritten.is_empty() && existing.added.is_empty();
        }

        let mut tracked_lower: HashSet<String> =
            HashSet::with_capacity(existing.overwritten.len() + existing.added.len());

        for (rel, is_overwritten) in existing
            .overwritten
            .iter()
            .map(|r| (r, true))
            .chain(existing.added.iter().map(|r| (r, false)))
        {
            let Some(rel_path) = Self::sanitize_rel_content_path(rel) else {
                return false;
            };
            let rel_lower = rel.to_ascii_lowercase();
            let Some(&expected_size) = expected_sizes_lower.get(&rel_lower) else {
                return false;
            };
            if existing.deployed_sizes.get(&rel_lower).copied() != Some(expected_size) {
                return false;
            }
            if is_overwritten && !vanilla_backup_dir.join(&rel_path).is_file() {
                return false;
            }
            let dest_file = target_content.join(&rel_path);
            let Ok(meta) = fs::metadata(&dest_file) else {
                return false;
            };
            if !meta.is_file() {
                return false;
            }
            if !Self::is_theme_managed_content_rel(&rel_lower, config)
                && meta.len() != expected_size
            {
                return false;
            }
            tracked_lower.insert(rel_lower);
        }

        tracked_lower.len() == expected_sizes_lower.len()
    }

    pub fn apply_mods(version_dir: &Path, config: &AppConfig) -> std::io::Result<()> {
        // 1. Purge any corrupt placeholders from mods directory
        Self::clean_corrupt_placeholders();

        let target_content = version_dir.join("content");
        let manifest_path = version_dir.join(".oxidestrap_mod_manifest.json");
        let vanilla_backup_dir = version_dir.join(".oxidestrap_vanilla_backup");

        // Single-pass scan of enabled mod packs (in priority order) and loose mods/content files
        let enabled_pack_dirs = Self::collect_enabled_mod_pack_dirs(&Paths::mod_packs_dir(), config);
        let mut active_packs: Vec<(String, Vec<CollectedDeployFile>)> = Vec::new();
        for (pack_name, pack_path) in enabled_pack_dirs {
            let files = Self::collect_pack_deploy_entries(&pack_path, &target_content, config)?;
            if !files.is_empty() {
                active_packs.push((pack_name, files));
            }
        }

        let mut loose_files: Vec<CollectedDeployFile> = Vec::new();
        let source_content = Paths::mods_dir().join("content");
        if source_content.is_dir() {
            Self::collect_deploy_entries_recursive(
                &source_content,
                &target_content,
                &target_content,
                config,
                &mut loose_files,
            )?;
        }

        let has_any_mod_files = !active_packs.is_empty() || !loose_files.is_empty();
        let manifest_exists = manifest_path.is_file();

        // Fast-path: no active pack/loose mods and nothing previously deployed -> jump straight to theme sync
        let mut skipped_incremental = !has_any_mod_files && !manifest_exists;

        let mut current_fingerprint: Option<String> = None;
        let mut expected_sizes_lower: BTreeMap<String, u64> = BTreeMap::new();

        if !skipped_incremental {
            // Compute winning expected sizes in deployment order (lowest priority -> highest priority -> loose mods)
            for (_, files) in active_packs.iter().rev() {
                for f in files {
                    expected_sizes_lower.insert(f.rel_str.to_ascii_lowercase(), f.size);
                }
            }
            for f in &loose_files {
                expected_sizes_lower.insert(f.rel_str.to_ascii_lowercase(), f.size);
            }

            let fp = Self::compute_active_mods_fingerprint(&active_packs, &loose_files, config);
            if manifest_exists && has_any_mod_files {
                if let Ok(raw) = fs::read_to_string(&manifest_path) {
                    if let Ok(existing) = serde_json::from_str::<ModDeployManifest>(&raw) {
                        if Self::verify_deployed_manifest_intact(
                            &existing,
                            &fp,
                            &expected_sizes_lower,
                            &target_content,
                            &vanilla_backup_dir,
                            config,
                        ) {
                            skipped_incremental = true;
                        }
                    }
                }
            }
            current_fingerprint = Some(fp);
        }

        if !skipped_incremental {
            // Restore/clean any previously deployed mod files before applying active packs
            // so disabling or deleting a pack cleanly reverts vanilla assets and removes added files.
            Self::restore_tracked_manifest_files(version_dir)?;

            let mut manifest = ModDeployManifest::default();
            let mut deploy_res: std::io::Result<()> = Ok(());

            // 2. Apply enabled Mod Packs in reverse priority order so index 0 (highest priority) writes last and wins
            for (_, files) in active_packs.iter().rev() {
                if let Err(e) = Self::copy_collected_files_parallel_tracked(
                    files,
                    &target_content,
                    &vanilla_backup_dir,
                    &mut manifest,
                ) {
                    deploy_res = Err(e);
                    break;
                }
            }

            // 3. Mirror loose user asset files from OxideStrap mods/content directory
            if deploy_res.is_ok() && !loose_files.is_empty() {
                if let Err(e) = Self::copy_collected_files_parallel_tracked(
                    &loose_files,
                    &target_content,
                    &vanilla_backup_dir,
                    &mut manifest,
                ) {
                    deploy_res = Err(e);
                }
            }

            if deploy_res.is_ok() {
                manifest.mod_fingerprint = current_fingerprint;
                manifest.deployed_sizes = expected_sizes_lower;
            }

            if !manifest.overwritten.is_empty() || !manifest.added.is_empty() {
                if let Ok(json) = serde_json::to_string_pretty(&manifest) {
                    let _ = crate::config::atomic_write_file(&manifest_path, &json);
                }
            }

            deploy_res?;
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

    fn is_protected_binary_path(path: &Path) -> bool {
        path.extension()
            .and_then(|e| e.to_str())
            .map_or(false, |ext| {
                ext.eq_ignore_ascii_case("exe") || ext.eq_ignore_ascii_case("dll")
            })
    }

    fn sanitize_rel_content_path(rel: &str) -> Option<PathBuf> {
        let trimmed = rel.trim();
        if trimmed.is_empty() || trimmed.contains('\0') || trimmed.contains(':') {
            return None;
        }
        let mut out = PathBuf::new();
        for comp in Path::new(trimmed).components() {
            match comp {
                std::path::Component::Normal(seg) => out.push(seg),
                _ => return None,
            }
        }
        if out.as_os_str().is_empty() || Self::is_protected_binary_path(&out) {
            return None;
        }
        Some(out)
    }

    fn prune_empty_parent_dirs(start_dir: Option<&Path>, stop_at: &Path) {
        let mut cur = start_dir;
        while let Some(dir) = cur {
            if dir == stop_at || !dir.starts_with(stop_at) {
                break;
            }
            let is_empty = fs::read_dir(dir)
                .map(|mut d| d.next().is_none())
                .unwrap_or(false);
            if !is_empty || fs::remove_dir(dir).is_err() {
                break;
            }
            cur = dir.parent();
        }
    }

    fn restore_tracked_manifest_files(version_dir: &Path) -> std::io::Result<()> {
        let target_content = version_dir.join("content");
        let manifest_path = version_dir.join(".oxidestrap_mod_manifest.json");
        let vanilla_backup_dir = version_dir.join(".oxidestrap_vanilla_backup");

        if !manifest_path.is_file() {
            return Ok(());
        }

        let mut restore_err: Option<std::io::Error> = None;
        match fs::read_to_string(&manifest_path) {
            Ok(raw) => match serde_json::from_str::<ModDeployManifest>(&raw) {
                Ok(manifest) => {
                    for rel in &manifest.overwritten {
                        if let Some(rel_path) = Self::sanitize_rel_content_path(rel) {
                            let backup_file = vanilla_backup_dir.join(&rel_path);
                            let dest_file = target_content.join(&rel_path);
                            if !Self::is_protected_binary_path(&dest_file) {
                                if !backup_file.is_file() {
                                    eprintln!(
                                        "[OxideStrap] Missing vanilla backup file {:?} for overwritten mod target {:?}",
                                        backup_file, dest_file
                                    );
                                    if restore_err.is_none() {
                                        restore_err = Some(std::io::Error::new(
                                            std::io::ErrorKind::NotFound,
                                            format!(
                                                "Missing vanilla backup file {:?} for overwritten mod target {:?}",
                                                backup_file, dest_file
                                            ),
                                        ));
                                    }
                                    continue;
                                }
                                if let Some(parent) = dest_file.parent() {
                                    if let Err(e) = fs::create_dir_all(parent) {
                                        eprintln!(
                                            "[OxideStrap] Failed to create parent dir for {:?}: {}",
                                            dest_file, e
                                        );
                                        if restore_err.is_none() {
                                            restore_err = Some(e);
                                        }
                                        continue;
                                    }
                                }
                                if let Err(e) = Self::clear_readonly_if_set(&dest_file) {
                                    eprintln!(
                                        "[OxideStrap] Failed to clear read-only on {:?}: {}",
                                        dest_file, e
                                    );
                                    if restore_err.is_none() {
                                        restore_err = Some(e);
                                    }
                                    continue;
                                }
                                match fs::copy(&backup_file, &dest_file) {
                                    Ok(_) => {
                                        let _ = Self::clear_readonly_if_set(&dest_file);
                                    }
                                    Err(e) => {
                                        eprintln!(
                                            "[OxideStrap] Failed to restore {:?} from {:?}: {}",
                                            dest_file, backup_file, e
                                        );
                                        if restore_err.is_none() {
                                            restore_err = Some(e);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    for rel in &manifest.added {
                        if let Some(rel_path) = Self::sanitize_rel_content_path(rel) {
                            let dest_file = target_content.join(&rel_path);
                            if dest_file.is_file() && !Self::is_protected_binary_path(&dest_file) {
                                let _ = Self::clear_readonly_if_set(&dest_file);
                                if fs::remove_file(&dest_file).is_ok() {
                                    Self::prune_empty_parent_dirs(dest_file.parent(), &target_content);
                                }
                            }
                        }
                    }
                }
                Err(e) => {
                    restore_err = Some(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("Failed to parse mod deploy manifest {:?}: {}", manifest_path, e),
                    ));
                }
            },
            Err(e) => {
                restore_err = Some(e);
            }
        }
        if let Some(err) = restore_err {
            return Err(err);
        }
        let _ = fs::remove_file(&manifest_path);
        if vanilla_backup_dir.exists() {
            let _ = fs::remove_dir_all(&vanilla_backup_dir);
        }
        Ok(())
    }

    /// Restores vanilla fonts, death sounds, cursors, and removes/restores deployed mod files
    /// inside `version_dir` for Safe Mode without modifying `mods/`, `config.json`, or any `.exe`.
    pub fn strip_mods_for_safe_mode(version_dir: &Path) -> std::io::Result<()> {
        let vanilla_cfg = AppConfig::default();
        let _ = Self::apply_font_theme(version_dir, &vanilla_cfg);
        let _ = Self::apply_sound_theme(version_dir, &vanilla_cfg);
        let _ = Self::apply_cursor_theme(version_dir, &vanilla_cfg);

        let target_content = version_dir.join("content");
        let vanilla_backup_dir = version_dir.join(".oxidestrap_vanilla_backup");

        Self::restore_tracked_manifest_files(version_dir)?;
        if vanilla_backup_dir.exists() {
            let _ = fs::remove_dir_all(&vanilla_backup_dir);
        }

        // Pre-manifest fallback sweep: remove loose or pack mod files that match bytes in `mods/`
        if target_content.is_dir() {
            let mut mod_sources: Vec<(PathBuf, PathBuf)> = Vec::new();
            let packs_dir = Paths::mod_packs_dir();
            if packs_dir.is_dir() {
                if let Ok(entries) = fs::read_dir(&packs_dir) {
                    for entry in entries.flatten() {
                        let pack_path = entry.path();
                        if !pack_path.is_dir() || entry.file_name().to_string_lossy().starts_with('.') {
                            continue;
                        }
                        let content_sub = pack_path.join("content");
                        if content_sub.is_dir() {
                            Self::collect_sweep_sources(&content_sub, &content_sub, &mut mod_sources);
                            if let Ok(sib_entries) = fs::read_dir(&pack_path) {
                                for sib in sib_entries.flatten() {
                                    let fname = sib.file_name().to_string_lossy().to_string();
                                    if fname.starts_with('.')
                                        || fname.eq_ignore_ascii_case("content")
                                        || fname.eq_ignore_ascii_case("__MACOSX")
                                    {
                                        continue;
                                    }
                                    let p = sib.path();
                                    if p.is_dir() {
                                        Self::collect_sweep_sources(&pack_path, &p, &mut mod_sources);
                                    } else if p.is_file() && !Self::is_corrupt_placeholder(&p) {
                                        if let Ok(rel) = p.strip_prefix(&pack_path) {
                                            mod_sources.push((rel.to_path_buf(), p));
                                        }
                                    }
                                }
                            }
                        } else {
                            Self::collect_sweep_sources(&pack_path, &pack_path, &mut mod_sources);
                        }
                    }
                }
            }
            let loose_content = Paths::mods_dir().join("content");
            if loose_content.is_dir() {
                Self::collect_sweep_sources(&loose_content, &loose_content, &mut mod_sources);
            }

            for (rel_path, src_path) in mod_sources {
                if Self::is_protected_binary_path(&rel_path) {
                    continue;
                }
                let rel_norm = rel_path
                    .to_string_lossy()
                    .replace('\\', "/")
                    .to_ascii_lowercase();
                if rel_norm.starts_with("fonts/")
                    || rel_norm.starts_with("sounds/")
                    || rel_norm.starts_with("textures/cursors/keyboardmouse/")
                {
                    continue;
                }
                let dest = target_content.join(&rel_path);
                if dest.is_file() && !Self::is_protected_binary_path(&dest) {
                    if files_equal_streaming(&dest, &src_path).unwrap_or(false) {
                        let _ = Self::clear_readonly_if_set(&dest);
                        if fs::remove_file(&dest).is_ok() {
                            Self::prune_empty_parent_dirs(dest.parent(), &target_content);
                        }
                    }
                }
            }
        }

        Ok(())
    }

    fn collect_sweep_sources(base: &Path, dir: &Path, out: &mut Vec<(PathBuf, PathBuf)>) {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    Self::collect_sweep_sources(base, &p, out);
                } else if p.is_file() && !Self::is_corrupt_placeholder(&p) {
                    if let Ok(rel) = p.strip_prefix(base) {
                        out.push((rel.to_path_buf(), p));
                    }
                }
            }
        }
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

    fn run_file_copies_bounded<T: Sync, F>(items: &[T], op: F) -> std::io::Result<()>
    where
        F: Fn(&T) -> std::io::Result<()> + Sync,
    {
        if items.len() < 8 {
            for item in items {
                op(item)?;
            }
            return Ok(());
        }

        let workers = items.len().min(4);
        let next = AtomicUsize::new(0);
        let aborted = AtomicBool::new(false);
        let first_err: Mutex<Option<std::io::Error>> = Mutex::new(None);

        std::thread::scope(|s| {
            for _ in 0..workers {
                let next_ref = &next;
                let aborted_ref = &aborted;
                let err_ref = &first_err;
                let op_ref = &op;
                s.spawn(move || loop {
                    if aborted_ref.load(Ordering::Acquire) {
                        break;
                    }
                    let idx = next_ref.fetch_add(1, Ordering::Relaxed);
                    if idx >= items.len() {
                        break;
                    }
                    if let Err(e) = op_ref(&items[idx]) {
                        aborted_ref.store(true, Ordering::Release);
                        if let Ok(mut g) = err_ref.lock() {
                            if g.is_none() {
                                *g = Some(e);
                            }
                        }
                        break;
                    }
                });
            }
        });

        if let Ok(mut g) = first_err.lock() {
            if let Some(e) = g.take() {
                return Err(e);
            }
        }
        Ok(())
    }

    fn copy_collected_files_parallel_tracked(
        files: &[CollectedDeployFile],
        manifest_root: &Path,
        vanilla_backup_dir: &Path,
        manifest: &mut ModDeployManifest,
    ) -> std::io::Result<()> {
        if files.is_empty() {
            return Ok(());
        }

        // Pre-create all unique destination directories sequentially to eliminate directory lock contention
        let mut dirs: Vec<&Path> = files.iter().filter_map(|f| f.dst.parent()).collect();
        dirs.sort();
        dirs.dedup();
        for dir in dirs {
            let _ = fs::create_dir_all(dir);
        }

        let mut known_overwritten: HashSet<String> = manifest
            .overwritten
            .iter()
            .map(|s| s.to_ascii_lowercase())
            .collect();
        let mut known_added: HashSet<String> = manifest
            .added
            .iter()
            .map(|s| s.to_ascii_lowercase())
            .collect();
        let mut pending_overwritten: Vec<String> = Vec::new();
        let mut pending_added: Vec<String> = Vec::new();

        for f in files {
            if let Ok(rel) = f.dst.strip_prefix(manifest_root) {
                let rel_lower = f.rel_str.to_ascii_lowercase();
                if known_overwritten.contains(&rel_lower) || known_added.contains(&rel_lower) {
                    continue;
                }
                if f.dst.is_file() {
                    let backup_target = vanilla_backup_dir.join(rel);
                    if !backup_target.is_file() {
                        if let Some(parent) = backup_target.parent() {
                            fs::create_dir_all(parent)?;
                        }
                        fs::copy(&f.dst, &backup_target)?;
                        Self::clear_readonly_if_set(&backup_target)?;
                    }
                    pending_overwritten.push(f.rel_str.clone());
                    known_overwritten.insert(rel_lower);
                } else {
                    pending_added.push(f.rel_str.clone());
                    known_added.insert(rel_lower);
                }
            }
        }

        manifest.overwritten.extend(pending_overwritten);
        manifest.added.extend(pending_added);

        Self::run_file_copies_bounded(files, |f| {
            Self::copy_file_overwrite_if_changed(&f.src, &f.dst)
        })
    }

    fn copy_file_overwrite_if_changed(src_path: &Path, dest_path: &Path) -> std::io::Result<()> {
        if dest_path.is_file() {
            if files_equal_streaming(src_path, dest_path).unwrap_or(false) {
                Self::clear_readonly_if_set(dest_path)?;
                return Ok(());
            }
            Self::clear_readonly_if_set(dest_path)?;
        }
        fs::copy(src_path, dest_path)?;
        Self::clear_readonly_if_set(dest_path)?;
        Ok(())
    }

    #[allow(dead_code)]
    fn copy_recursive_parallel(src: &Path, dst: &Path, config: &AppConfig) -> std::io::Result<()> {
        let mut files = Vec::new();
        Self::collect_files(src, dst, &mut files, config)?;

        // Pre-create all unique destination directories sequentially to eliminate directory lock contention
        let mut dirs: Vec<_> = files.iter().filter_map(|(_, d)| d.parent()).collect();
        dirs.sort();
        dirs.dedup();
        for dir in dirs {
            let _ = fs::create_dir_all(dir);
        }

        Self::run_file_copies_bounded(&files, |(src_path, dest_path)| {
            Self::copy_file_overwrite_if_changed(src_path, dest_path)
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
        struct OxideDirGuard(PathBuf);
        impl Drop for OxideDirGuard {
            fn drop(&mut self) {
                Paths::set_test_oxidestrap_dir(None);
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let temp_ox = std::env::temp_dir().join(format!("oxidestrap_mod_dirs_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_ox);
        let _guard = OxideDirGuard(temp_ox.clone());
        Paths::set_test_oxidestrap_dir(Some(temp_ox));

        let res = AssetModManager::ensure_mod_directories();
        assert!(res.is_ok());
        let sounds = Paths::mods_dir().join("content").join("sounds");
        assert!(sounds.exists());
    }

    #[test]
    fn test_parallel_mod_copy() {
        let pid = std::process::id();
        let temp_src = std::env::temp_dir().join(format!("oxidestrap_mod_test_src_{}", pid));
        let temp_dst = std::env::temp_dir().join(format!("oxidestrap_mod_test_dst_{}", pid));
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

        // Custom Windows .cur with native hotspot (4, 2) bakes tip pixel onto exact Roblox center!
        let mut cur_buf = Vec::new();
        let wi = 32usize;
        let hi = 32usize;
        let dib_size = 40 + wi * 4 * hi + ((wi + 31) / 32) * 4 * hi;
        cur_buf.extend_from_slice(&0u16.to_le_bytes());
        cur_buf.extend_from_slice(&2u16.to_le_bytes()); // .cur
        cur_buf.extend_from_slice(&1u16.to_le_bytes());
        cur_buf.push(32);
        cur_buf.push(32);
        cur_buf.push(0);
        cur_buf.push(0);
        cur_buf.extend_from_slice(&4u16.to_le_bytes()); // native hotspot X = 4
        cur_buf.extend_from_slice(&2u16.to_le_bytes()); // native hotspot Y = 2
        cur_buf.extend_from_slice(&(dib_size as u32).to_le_bytes());
        cur_buf.extend_from_slice(&22u32.to_le_bytes());
        cur_buf.extend_from_slice(&40u32.to_le_bytes());
        cur_buf.extend_from_slice(&(wi as i32).to_le_bytes());
        cur_buf.extend_from_slice(&((hi * 2) as i32).to_le_bytes());
        cur_buf.extend_from_slice(&1u16.to_le_bytes());
        cur_buf.extend_from_slice(&32u16.to_le_bytes());
        cur_buf.extend_from_slice(&[0u8; 24]);
        for src_row in 0..hi {
            for x in 0..wi {
                // y = 2 -> bottom-up src_row = hi - 1 - 2 = 29, x = 4
                if src_row == hi - 3 && x == 4 {
                    cur_buf.extend_from_slice(&[255, 10, 200, 255]); // BGRA -> RGBA(200,10,255,255)
                } else {
                    cur_buf.extend_from_slice(&[0, 0, 0, 0]);
                }
            }
        }
        cur_buf.extend_from_slice(&vec![0xFFu8; ((wi + 31) / 32) * 4 * hi]);

        let cur_path = temp_root.join("precision.cur");
        fs::write(&cur_path, &cur_buf).unwrap();
        cfg.cursor_theme = CursorTheme::Custom;
        cfg.custom_cursor_path = Some(cur_path.to_string_lossy().to_string());
        cfg.custom_cursor_hotspot_mode = crate::config::CursorHotspotMode::Auto;
        AssetModManager::apply_cursor_theme(&temp_root.join("version"), &cfg).unwrap();
        let baked_bytes = fs::read(cursors_dir.join("ArrowCursor.png")).unwrap();
        let (bw, bh, brgba) = AssetModManager::decode_png_rgba(&baked_bytes).unwrap();
        assert_eq!((bw, bh), (60, 60)); // half = max(4, 28, 2, 30) = 30 -> 60x60
        let cidx = ((bh as usize / 2) * bw as usize + (bw as usize / 2)) * 4;
        assert_eq!(&brgba[cidx..cidx + 4], &[200, 10, 255, 255]);

        let _ = fs::remove_dir_all(&temp_root);
    }

    struct TestOxideDirGuard {
        root: PathBuf,
    }

    impl TestOxideDirGuard {
        fn new(label: &str) -> Self {
            let seq = PACK_STAGING_SEQ.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!(
                "oxidestrap_m4_unit_{}_{}_{}",
                label,
                std::process::id(),
                seq
            ));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(root.join("mods").join("packs")).unwrap();
            Paths::set_test_oxidestrap_dir(Some(root.clone()));
            Self { root }
        }
    }

    impl Drop for TestOxideDirGuard {
        fn drop(&mut self) {
            Paths::set_test_oxidestrap_dir(None);
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn test_mod_pack_priority_reconcile_move_and_overwrite_including_readonly_and_safe_mode() {
        let guard = TestOxideDirGuard::new("priority_overwrite");
        let packs_dir = Paths::mod_packs_dir();

        let pack_a = packs_dir.join("Alpha").join("content").join("textures");
        let pack_b = packs_dir.join("Beta").join("content").join("textures");
        fs::create_dir_all(&pack_a).unwrap();
        fs::create_dir_all(&pack_b).unwrap();
        fs::write(pack_a.join("sky.png"), b"ALPHA_SKY").unwrap();
        fs::write(pack_a.join("alpha_only.png"), b"ALPHA_ONLY").unwrap();
        fs::write(pack_b.join("sky.png"), b"BETA_SKY").unwrap();
        fs::write(pack_b.join("beta_only.png"), b"BETA_ONLY").unwrap();

        let reconciled = AssetModManager::reconcile_mod_pack_order(
            &["Beta".into(), "Alpha".into(), "Gamma".into()],
            &["beta".into(), "MissingPack".into()],
        );
        assert_eq!(reconciled, vec!["Beta", "Alpha", "Gamma"]);

        let mut cfg = AppConfig::default();
        cfg.mod_pack_order = vec!["Beta".into(), "Alpha".into()];
        let (packs, conflicts) = AssetModManager::scan_mod_packs_in(&packs_dir, &cfg);
        assert_eq!(
            packs.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            vec!["Beta", "Alpha"]
        );
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].winner(), Some("Beta"));
        assert_eq!(conflicts[0].packs, vec!["Beta".to_string(), "Alpha".to_string()]);

        // Prepare fake version dir with read-only vanilla sky.png
        let version_dir = guard.root.join("version");
        let ver_tex = version_dir.join("content").join("textures");
        fs::create_dir_all(&ver_tex).unwrap();
        let target_sky = ver_tex.join("sky.png");
        fs::write(&target_sky, b"VANILLA_SKY").unwrap();
        let mut perms = fs::metadata(&target_sky).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&target_sky, perms).unwrap();

        // Beta is #1 -> Beta wins on disk
        AssetModManager::apply_mods(&version_dir, &cfg).unwrap();
        assert_eq!(fs::read(&target_sky).unwrap(), b"BETA_SKY");
        assert_eq!(fs::read(ver_tex.join("alpha_only.png")).unwrap(), b"ALPHA_ONLY");
        assert_eq!(fs::read(ver_tex.join("beta_only.png")).unwrap(), b"BETA_ONLY");

        // Mark target read-only again, then Move Alpha Up to #1 -> Alpha must overwrite Beta!
        let mut perms2 = fs::metadata(&target_sky).unwrap().permissions();
        perms2.set_readonly(true);
        fs::set_permissions(&target_sky, perms2).unwrap();
        assert!(AssetModManager::move_mod_pack_in(&packs_dir, &mut cfg, "Alpha", -1));
        assert_eq!(cfg.mod_pack_order, vec!["Alpha", "Beta"]);
        assert!(!AssetModManager::move_mod_pack_in(&packs_dir, &mut cfg, "Alpha", -1));

        let (_, conflicts2) = AssetModManager::scan_mod_packs_in(&packs_dir, &cfg);
        assert_eq!(conflicts2[0].winner(), Some("Alpha"));

        AssetModManager::apply_mods(&version_dir, &cfg).unwrap();
        assert_eq!(fs::read(&target_sky).unwrap(), b"ALPHA_SKY");

        // Safe Mode restores original vanilla sky.png and removes added files
        AssetModManager::strip_mods_for_safe_mode(&version_dir).unwrap();
        assert_eq!(fs::read(&target_sky).unwrap(), b"VANILLA_SKY");
        assert!(!ver_tex.join("alpha_only.png").exists());
        assert!(!ver_tex.join("beta_only.png").exists());
    }

    fn write_test_zip(zip_path: &Path, entries: &[(&str, &[u8])]) {
        use std::io::Write;
        let file = fs::File::create(zip_path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        for (name, bytes) in entries {
            writer.start_file(*name, opts).unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap();
    }

    #[test]
    fn test_zip_mod_pack_importer_root_normalization_and_collisions() {
        let guard = TestOxideDirGuard::new("zip_norm");
        let packs_dir = Paths::mod_packs_dir();

        // 1. Direct content/...
        let z1 = guard.root.join("DirectPack.zip");
        write_test_zip(&z1, &[("content/textures/a.png", b"A")]);
        let p1 = AssetModManager::import_mod_pack_from_zip_in(&packs_dir, &z1).unwrap();
        assert_eq!(p1.name, "DirectPack");
        assert_eq!(p1.rel_paths, vec!["textures/a.png"]);

        // 2. Collision -> DirectPack_2
        let p1_dup = AssetModManager::import_mod_pack_from_zip_in(&packs_dir, &z1).unwrap();
        assert_eq!(p1_dup.name, "DirectPack_2");

        // 3. Single wrapper + content/ + __MACOSX ignored
        let z2 = guard.root.join("WrappedPack.zip");
        write_test_zip(
            &z2,
            &[
                ("SomeWrapper/Content/textures/ui.png", b"UI"),
                ("__MACOSX/._ui.png", b"JUNK"),
            ],
        );
        let p2 = AssetModManager::import_mod_pack_from_zip_in(&packs_dir, &z2).unwrap();
        assert_eq!(p2.name, "WrappedPack");
        assert!(packs_dir.join("WrappedPack/content/textures/ui.png").is_file());
        assert!(!packs_dir.join("WrappedPack/content/__MACOSX").exists());

        // 4. Single wrapper without content/ -> MyPack/textures/sky.png -> content/textures/sky.png
        let z3 = guard.root.join("NoContentWrapper.zip");
        write_test_zip(&z3, &[("Outer/textures/sky.png", b"SKY")]);
        let p3 = AssetModManager::import_mod_pack_from_zip_in(&packs_dir, &z3).unwrap();
        assert_eq!(p3.rel_paths, vec!["textures/sky.png"]);

        // 5. Root textures/... (recognized Roblox content root must NOT be stripped)
        let z4 = guard.root.join("RootTextures.zip");
        write_test_zip(&z4, &[("textures/hud.png", b"HUD")]);
        let p4 = AssetModManager::import_mod_pack_from_zip_in(&packs_dir, &z4).unwrap();
        assert_eq!(p4.rel_paths, vec!["textures/hud.png"]);

        // 6. Windows reserved zip filename falls back to ImportedPack
        let z5 = guard.root.join("CON.zip");
        write_test_zip(&z5, &[("content/textures/c.png", b"C")]);
        let p5 = AssetModManager::import_mod_pack_from_zip_in(&packs_dir, &z5).unwrap();
        assert_eq!(p5.name, "ImportedPack");
        assert_eq!(AssetModManager::sanitize_mod_pack_name("AUX"), "ImportedPack");
    }

    #[test]
    fn test_zip_mod_pack_importer_rejects_security_hazards() {
        let guard = TestOxideDirGuard::new("zip_sec");
        let packs_dir = Paths::mod_packs_dir();

        let bad_names = [
            "../evil.txt",
            "..\\evil.txt",
            "/abs.txt",
            "C:\\evil.txt",
            "\\\\unc\\share\\bad.txt",
            "content/textures/file.png:ads",
            "content/NUL.png",
            "content/textures/trailing.",
            "content/textures/trailing ",
            "content/malware.exe",
            "content/hook.dll",
        ];

        for (idx, bad) in bad_names.iter().enumerate() {
            let z = guard.root.join(format!("bad_{}.zip", idx));
            write_test_zip(&z, &[(bad, b"BAD"), ("content/textures/ok.png", b"OK")]);
            let res = AssetModManager::import_mod_pack_from_zip_in(&packs_dir, &z);
            assert!(res.is_err(), "Expected rejection for '{}'", bad);
        }

        // Symlink entry must also be rejected
        let z_sym = guard.root.join("bad_symlink.zip");
        {
            let file = fs::File::create(&z_sym).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            writer
                .add_symlink("content/textures/link.png", "../target.png", zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.finish().unwrap();
        }
        assert!(AssetModManager::import_mod_pack_from_zip_in(&packs_dir, &z_sym).is_err());

        // Zero leftover pack directories or staging directories in packs_dir
        let remaining: Vec<_> = fs::read_dir(&packs_dir).unwrap().flatten().collect();
        assert!(remaining.is_empty(), "No packs/staging dirs should remain: {:?}", remaining);
    }

    #[test]
    fn test_import_mod_pack_from_dir_and_loose_files() {
        let guard = TestOxideDirGuard::new("dir_loose");
        let packs_dir = Paths::mod_packs_dir();

        let folder = guard.root.join("Cool Folder!");
        fs::create_dir_all(folder.join("textures")).unwrap();
        fs::write(folder.join("textures").join("crosshair.png"), b"PNG").unwrap();
        let dir_pack = AssetModManager::import_mod_pack_from_dir_in(&packs_dir, &folder).unwrap();
        assert_eq!(dir_pack.name, "Cool_Folder");
        assert_eq!(dir_pack.rel_paths, vec!["textures/crosshair.png"]);

        let ogg = guard.root.join("custom_ouch.ogg");
        let ttf = guard.root.join("custom_font.ttf");
        let png = guard.root.join("custom_tex.png");
        fs::write(&ogg, crate::assets::SOUND_CLASSIC_OOF).unwrap();
        fs::write(&ttf, b"TTF_BYTES").unwrap();
        fs::write(&png, b"PNG_BYTES").unwrap();
        let loose_pack = AssetModManager::import_mod_files_as_pack_in(
            &packs_dir,
            &[ogg, ttf, png],
        )
        .unwrap();
        assert_eq!(
            loose_pack.rel_paths,
            vec![
                "fonts/custom_font.ttf".to_string(),
                "sounds/custom_ouch.ogg".to_string(),
                "textures/custom_tex.png".to_string(),
            ]
        );

        let exe = guard.root.join("bad.exe");
        fs::write(&exe, b"MZ").unwrap();
        assert!(AssetModManager::import_mod_files_as_pack_in(&packs_dir, &[exe]).is_err());
    }

    #[test]
    fn test_readonly_mod_pack_files_apply_import_and_safe_mode_restore_vanilla() {
        let guard = TestOxideDirGuard::new("readonly_safe_mode");
        let packs_dir = Paths::mod_packs_dir();

        // 1. Direct ReadOnlyPack with readonly = true source files (overwriting + added)
        let ro_pack_tex = packs_dir.join("ReadOnlyPack").join("content").join("textures");
        fs::create_dir_all(&ro_pack_tex).unwrap();
        let src_sky = ro_pack_tex.join("sky.png");
        let src_added = ro_pack_tex.join("added_ro.png");
        fs::write(&src_sky, b"RO_PACK_SKY").unwrap();
        fs::write(&src_added, b"RO_PACK_ADDED").unwrap();
        for p in [&src_sky, &src_added] {
            let mut perms = fs::metadata(p).unwrap().permissions();
            perms.set_readonly(true);
            fs::set_permissions(p, perms).unwrap();
        }

        // 2. Imported folder & loose files with readonly = true must not stay readonly in mods/packs/
        let drop_src_dir = guard.root.join("DropReadOnlyFolder");
        fs::create_dir_all(drop_src_dir.join("textures")).unwrap();
        let drop_dir_file = drop_src_dir.join("textures").join("drop_tex.png");
        fs::write(&drop_dir_file, b"DROP_RO_TEX").unwrap();
        let mut dir_perms = fs::metadata(&drop_dir_file).unwrap().permissions();
        dir_perms.set_readonly(true);
        fs::set_permissions(&drop_dir_file, dir_perms).unwrap();
        let imported_dir_pack =
            AssetModManager::import_mod_pack_from_dir_in(&packs_dir, &drop_src_dir).unwrap();
        assert!(
            !fs::metadata(imported_dir_pack.path.join("content/textures/drop_tex.png"))
                .unwrap()
                .permissions()
                .readonly(),
            "imported folder mod file should have readonly cleared"
        );

        let loose_ro = guard.root.join("loose_ro.png");
        fs::write(&loose_ro, b"LOOSE_RO").unwrap();
        let mut loose_perms = fs::metadata(&loose_ro).unwrap().permissions();
        loose_perms.set_readonly(true);
        fs::set_permissions(&loose_ro, loose_perms).unwrap();
        let imported_loose_pack =
            AssetModManager::import_mod_files_as_pack_in(&packs_dir, &[loose_ro.clone()]).unwrap();
        assert!(
            !fs::metadata(imported_loose_pack.path.join("content/textures/loose_ro.png"))
                .unwrap()
                .permissions()
                .readonly(),
            "imported loose mod file should have readonly cleared"
        );

        // 3. Vanilla version_dir with sky.png
        let version_dir = guard.root.join("version");
        let ver_tex = version_dir.join("content").join("textures");
        fs::create_dir_all(&ver_tex).unwrap();
        let dst_sky = ver_tex.join("sky.png");
        let dst_added = ver_tex.join("added_ro.png");
        fs::write(&dst_sky, b"VANILLA_SKY").unwrap();

        let cfg = AppConfig::default();
        AssetModManager::apply_mods(&version_dir, &cfg).unwrap();
        assert_eq!(fs::read(&dst_sky).unwrap(), b"RO_PACK_SKY");
        assert_eq!(fs::read(&dst_added).unwrap(), b"RO_PACK_ADDED");
        assert!(
            !fs::metadata(&dst_sky).unwrap().permissions().readonly(),
            "apply_mods must not propagate readonly onto version_dir/content/sky.png"
        );
        assert!(
            !fs::metadata(&dst_added).unwrap().permissions().readonly(),
            "apply_mods must not propagate readonly onto version_dir/content/added_ro.png"
        );

        // Even if targets are later marked readonly externally, Safe Mode must restore vanilla & remove added
        for p in [&dst_sky, &dst_added] {
            let mut perms = fs::metadata(p).unwrap().permissions();
            perms.set_readonly(true);
            fs::set_permissions(p, perms).unwrap();
        }
        AssetModManager::strip_mods_for_safe_mode(&version_dir).unwrap();
        assert!(dst_sky.is_file(), "vanilla sky.png must NOT be deleted");
        assert_eq!(fs::read(&dst_sky).unwrap(), b"VANILLA_SKY");
        assert!(!fs::metadata(&dst_sky).unwrap().permissions().readonly());
        assert!(!dst_added.exists(), "added readonly mod file must be removed");

        // 4. If restoration of an overwritten file fails, backup & manifest must NOT be destroyed
        AssetModManager::apply_mods(&version_dir, &cfg).unwrap();
        fs::remove_file(&dst_sky).unwrap();
        fs::create_dir_all(&dst_sky).unwrap(); // make dest_file a directory so fs::copy fails
        let fail_res = AssetModManager::strip_mods_for_safe_mode(&version_dir);
        assert!(fail_res.is_err());
        assert!(version_dir.join(".oxidestrap_vanilla_backup/textures/sky.png").is_file());
        assert!(version_dir.join(".oxidestrap_mod_manifest.json").is_file());

        // Clean up readonly flags on source files so TestOxideDirGuard drops cleanly
        let _ = fs::remove_dir_all(&dst_sky);
        for p in [&src_sky, &src_added, &drop_dir_file, &loose_ro] {
            let _ = AssetModManager::clear_readonly_if_set(p);
        }
    }

    #[test]
    fn test_safe_mode_missing_backup_returns_err_and_preserves_manifest_and_asset() {
        let guard = TestOxideDirGuard::new("missing_backup_safe_mode");
        let packs_dir = Paths::mod_packs_dir();
        let pack_tex = packs_dir.join("FailPack").join("content").join("textures");
        fs::create_dir_all(&pack_tex).unwrap();
        fs::write(pack_tex.join("sky.png"), b"MOD_SKY").unwrap();
        fs::write(pack_tex.join("other.png"), b"MOD_OTHER").unwrap();

        let version_dir = guard.root.join("version");
        let ver_tex = version_dir.join("content").join("textures");
        fs::create_dir_all(&ver_tex).unwrap();
        let dst_sky = ver_tex.join("sky.png");
        let dst_other = ver_tex.join("other.png");
        fs::write(&dst_sky, b"VANILLA_SKY_B").unwrap();
        fs::write(&dst_other, b"VANILLA_OTHER").unwrap();

        AssetModManager::apply_mods(&version_dir, &AppConfig::default()).unwrap();
        assert_eq!(fs::read(&dst_sky).unwrap(), b"MOD_SKY");

        let backup_dir = version_dir.join(".oxidestrap_vanilla_backup");
        let manifest_path = version_dir.join(".oxidestrap_mod_manifest.json");
        fs::remove_file(backup_dir.join("textures").join("sky.png")).unwrap();

        let res = AssetModManager::strip_mods_for_safe_mode(&version_dir);
        assert!(res.is_err(), "strip_mods_for_safe_mode must fail when a vanilla backup file is missing");
        assert_eq!(res.unwrap_err().kind(), std::io::ErrorKind::NotFound);
        assert!(backup_dir.is_dir(), ".oxidestrap_vanilla_backup must be preserved on missing-backup failure");
        assert!(
            backup_dir.join("textures").join("other.png").is_file(),
            "other intact vanilla backups must be preserved"
        );
        assert!(manifest_path.is_file(), ".oxidestrap_mod_manifest.json must be preserved");
        assert!(dst_sky.is_file(), "un-restored sky.png must NOT be deleted by fallback sweep");
    }

    #[test]
    fn test_apply_mods_backup_failure_propagates_err_without_overwriting() {
        let guard = TestOxideDirGuard::new("backup_failure_propagation");
        let packs_dir = Paths::mod_packs_dir();
        let pack_tex = packs_dir.join("PackA").join("content").join("textures");
        fs::create_dir_all(&pack_tex).unwrap();
        fs::write(pack_tex.join("sky.png"), b"MOD_SKY").unwrap();

        // Case 1: blocking regular file at .oxidestrap_vanilla_backup
        let version_dir_1 = guard.root.join("version_1");
        let ver_tex_1 = version_dir_1.join("content").join("textures");
        fs::create_dir_all(&ver_tex_1).unwrap();
        let dst_sky_1 = ver_tex_1.join("sky.png");
        fs::write(&dst_sky_1, b"VANILLA_SKY").unwrap();
        fs::write(version_dir_1.join(".oxidestrap_vanilla_backup"), b"BLOCKING_FILE").unwrap();

        let res_1 = AssetModManager::apply_mods(&version_dir_1, &AppConfig::default());
        assert!(res_1.is_err(), "apply_mods must fail when .oxidestrap_vanilla_backup cannot be created");
        assert_eq!(fs::read(&dst_sky_1).unwrap(), b"VANILLA_SKY", "vanilla file must not be overwritten without backup");
        assert!(!version_dir_1.join(".oxidestrap_mod_manifest.json").exists());

        // Case 2: blocking regular file at .oxidestrap_vanilla_backup/textures
        let version_dir_2 = guard.root.join("version_2");
        let ver_tex_2 = version_dir_2.join("content").join("textures");
        fs::create_dir_all(&ver_tex_2).unwrap();
        let dst_sky_2 = ver_tex_2.join("sky.png");
        fs::write(&dst_sky_2, b"VANILLA_SKY").unwrap();
        let backup_dir_2 = version_dir_2.join(".oxidestrap_vanilla_backup");
        fs::create_dir_all(&backup_dir_2).unwrap();
        fs::write(backup_dir_2.join("textures"), b"BLOCKING_SUBDIR_FILE").unwrap();

        let res_2 = AssetModManager::apply_mods(&version_dir_2, &AppConfig::default());
        assert!(res_2.is_err(), "apply_mods must fail when backup subdir cannot be created");
        assert_eq!(fs::read(&dst_sky_2).unwrap(), b"VANILLA_SKY", "vanilla file must not be overwritten without backup");
        assert!(!version_dir_2.join(".oxidestrap_mod_manifest.json").exists());
    }

    #[test]
    fn test_monitor_hz_cursor_overlay_blanks_studio_only_and_restores_cleanly() {
        let base = std::env::temp_dir().join(format!(
            "test_cursor_overlay_mod_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let player_ver = base.join("player_ver");
        let studio_ver = base.join("studio_ver");
        let p_cursors = player_ver
            .join("content")
            .join("textures")
            .join("Cursors")
            .join("KeyboardMouse");
        let s_cursors = studio_ver
            .join("content")
            .join("textures")
            .join("Cursors")
            .join("KeyboardMouse");
        fs::create_dir_all(&p_cursors).unwrap();
        fs::create_dir_all(&s_cursors).unwrap();
        fs::write(studio_ver.join("RobloxStudioBeta.exe"), b"STUDIO_STUB").unwrap();

        let vanilla_bytes = crate::assets::CURSOR_2006_ARROW_PNG.to_vec();
        for name in AssetModManager::TARGET_CURSOR_FILES {
            fs::write(p_cursors.join(name), &vanilla_bytes).unwrap();
            fs::write(s_cursors.join(name), &vanilla_bytes).unwrap();
        }

        let mut cfg = AppConfig::default();
        cfg.cursor_theme = CursorTheme::Default;
        cfg.monitor_hz_cursor_overlay = true;

        // Regular Roblox Player is NEVER blanked (Player already paces its cursor natively)
        AssetModManager::apply_cursor_theme(&player_ver, &cfg).unwrap();
        assert_eq!(
            fs::read(p_cursors.join("ArrowCursor.png")).unwrap(),
            vanilla_bytes
        );

        // Roblox Studio gets valid 1x1 transparent PNG + backup preserved
        AssetModManager::sync_studio_cursor_overlay(&studio_ver, &cfg).unwrap();
        let blank_bytes = fs::read(s_cursors.join("ArrowCursor.png")).unwrap();
        let (bw, bh, brgba) = AssetModManager::decode_png_rgba(&blank_bytes).unwrap();
        assert_eq!((bw, bh), (1, 1));
        assert_eq!(brgba, vec![0, 0, 0, 0]);
        assert_eq!(
            fs::read(s_cursors.join(".backup_cursors").join("ArrowCursor.png")).unwrap(),
            vanilla_bytes
        );

        // Disabling overlay restores Studio's vanilla cursor cleanly even when apply_mods_to_studio = false
        cfg.monitor_hz_cursor_overlay = false;
        cfg.apply_mods_to_studio = false;
        AssetModManager::sync_studio_cursor_overlay(&studio_ver, &cfg).unwrap();
        assert_eq!(
            fs::read(s_cursors.join("ArrowCursor.png")).unwrap(),
            vanilla_bytes
        );

        // Animated .ani custom cursor auto-blanks BOTH Player and Studio (even with monitor_hz_cursor_overlay=false)
        // including ClickDetector/DragDetector hover sprites so nothing conflicts on top of the live overlay.
        let p_drag_dir = player_ver.join("content").join("textures").join("Cursors").join("DragDetector");
        fs::create_dir_all(&p_drag_dir).unwrap();
        let hover_orig = b"VANILLA_HOVER_CURSOR".to_vec();
        fs::write(p_drag_dir.join("HoverCursor.png"), &hover_orig).unwrap();

        let win_ani = std::path::Path::new(r"C:\Windows\Cursors\aero_busy.ani");
        if win_ani.is_file() {
            cfg.cursor_theme = CursorTheme::Custom;
            cfg.custom_cursor_path = Some(win_ani.to_string_lossy().to_string());
            assert!(AssetModManager::is_animated_custom_cursor(&cfg));
            assert!(AssetModManager::should_use_cursor_overlay(&cfg, false));
            assert!(AssetModManager::should_use_cursor_overlay(&cfg, true));

            AssetModManager::apply_cursor_theme(&player_ver, &cfg).unwrap();
            AssetModManager::sync_studio_cursor_overlay(&studio_ver, &cfg).unwrap();
            let (pw, ph, prgba) =
                AssetModManager::decode_png_rgba(&fs::read(p_cursors.join("ArrowCursor.png")).unwrap())
                    .unwrap();
            let (sw, sh, srgba) =
                AssetModManager::decode_png_rgba(&fs::read(s_cursors.join("ArrowCursor.png")).unwrap())
                    .unwrap();
            assert_eq!((pw, ph, prgba), (1, 1, vec![0, 0, 0, 0]));
            assert_eq!((sw, sh, srgba), (1, 1, vec![0, 0, 0, 0]));

            // ClickDetector DragCursor.png (created transparent) & DragDetector HoverCursor.png (blanked)
            let p_drag_cursor = player_ver.join("content").join("textures").join("DragCursor.png");
            let (dw, dh, drgba) =
                AssetModManager::decode_png_rgba(&fs::read(&p_drag_cursor).unwrap()).unwrap();
            assert_eq!((dw, dh, drgba), (1, 1, vec![0, 0, 0, 0]));
            let (hw, hh, hrgba) =
                AssetModManager::decode_png_rgba(&fs::read(p_drag_dir.join("HoverCursor.png")).unwrap())
                    .unwrap();
            assert_eq!((hw, hh, hrgba), (1, 1, vec![0, 0, 0, 0]));

            // Switching back to Default restores both Player and Studio vanilla backups & removes created DragCursor.png
            cfg.cursor_theme = CursorTheme::Default;
            cfg.custom_cursor_path = None;
            AssetModManager::apply_cursor_theme(&player_ver, &cfg).unwrap();
            AssetModManager::sync_studio_cursor_overlay(&studio_ver, &cfg).unwrap();
            assert_eq!(fs::read(p_cursors.join("ArrowCursor.png")).unwrap(), vanilla_bytes);
            assert_eq!(fs::read(s_cursors.join("ArrowCursor.png")).unwrap(), vanilla_bytes);
            assert_eq!(fs::read(p_drag_dir.join("HoverCursor.png")).unwrap(), hover_orig);
            assert!(!p_drag_cursor.exists(), "created DragCursor.png must be removed on restore");
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_multi_state_cursor_theme_sync_static_animated_tags_and_full_restore() {
        let base = std::env::temp_dir().join(format!(
            "test_multi_state_cursor_theme_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let ver = base.join("player_ver");
        let tex = ver.join("content").join("textures");
        let km = tex.join("Cursors").join("KeyboardMouse");
        let dd = tex.join("Cursors").join("DragDetector");
        fs::create_dir_all(&km).unwrap();
        fs::create_dir_all(&dd).unwrap();

        let vanilla_arrow = crate::assets::CURSOR_2006_ARROW_PNG.to_vec();
        let vanilla_hover = b"VANILLA_HOVER".to_vec();
        let vanilla_grab = b"VANILLA_GRAB".to_vec();
        let vanilla_ibeam = b"VANILLA_IBEAM".to_vec();
        let vanilla_shiftlock = b"VANILLA_SHIFTLOCK".to_vec();
        fs::write(km.join("ArrowCursor.png"), &vanilla_arrow).unwrap();
        fs::write(km.join("ArrowFarCursor.png"), &vanilla_arrow).unwrap();
        fs::write(km.join("IBeamCursor.png"), &vanilla_ibeam).unwrap();
        fs::write(dd.join("HoverCursor.png"), &vanilla_hover).unwrap();
        fs::write(dd.join("ActivatedCursor.png"), &vanilla_grab).unwrap();
        fs::write(tex.join("MouseLockedCursor.png"), &vanilla_shiftlock).unwrap();

        // Pre-create .backup_cursors with only ArrowCursor to verify per-file backup bug fix
        let bak_dir = km.join(".backup_cursors");
        fs::create_dir_all(&bak_dir).unwrap();
        fs::write(bak_dir.join("ArrowCursor.png"), &vanilla_arrow).unwrap();

        // Create two distinct static PNGs for Normal & Hover
        let static_normal_path = base.join("normal.png");
        let static_hover_path = base.join("hover.png");
        let normal_img = image::RgbaImage::from_pixel(16, 16, image::Rgba([255, 40, 40, 255]));
        let hover_img = image::RgbaImage::from_pixel(16, 16, image::Rgba([40, 255, 80, 255]));
        normal_img.save(&static_normal_path).unwrap();
        hover_img.save(&static_hover_path).unwrap();

        let mut theme = crate::config::CustomCursorTheme::new_named("MultiState");
        theme.normal.path = Some(static_normal_path.to_string_lossy().to_string());
        theme.hover.path = Some(static_hover_path.to_string_lossy().to_string());
        let theme_id = theme.id.clone();

        let mut cfg = AppConfig::default();
        cfg.cursor_theme = CursorTheme::Custom;
        cfg.custom_cursor_themes = vec![theme];
        cfg.active_custom_cursor_theme_id = Some(theme_id.clone());

        // 1. Static multi-state theme: bakes Normal + Hover directly, leaves Grab/IBeam/ShiftLock vanilla
        assert!(!AssetModManager::is_animated_custom_cursor(&cfg));
        assert!(!AssetModManager::should_use_cursor_overlay(&cfg, false));
        AssetModManager::apply_cursor_theme(&ver, &cfg).unwrap();

        assert_ne!(fs::read(km.join("ArrowCursor.png")).unwrap(), vanilla_arrow);
        assert_ne!(fs::read(dd.join("HoverCursor.png")).unwrap(), vanilla_hover);
        assert!(tex.join("DragCursor.png").is_file(), "static Hover must create DragCursor.png");
        assert!(bak_dir.join("extra_DragDetector_HoverCursor.png").is_file(), "per-file backup must work even when .backup_cursors already existed");
        assert_eq!(fs::read(dd.join("ActivatedCursor.png")).unwrap(), vanilla_grab);
        assert_eq!(fs::read(km.join("IBeamCursor.png")).unwrap(), vanilla_ibeam);
        assert_eq!(fs::read(tex.join("MouseLockedCursor.png")).unwrap(), vanilla_shiftlock);

        // 2. Upgrade Hover to an animated .ani cursor & assign static ShiftLock -> triggers overlay & A=2 role tags
        let win_ani = std::path::Path::new(r"C:\Windows\Cursors\aero_busy.ani");
        if win_ani.is_file() {
            cfg.custom_cursor_themes[0].hover.path = Some(win_ani.to_string_lossy().to_string());
            cfg.custom_cursor_themes[0].shift_lock.path =
                Some(static_normal_path.to_string_lossy().to_string());

            assert!(AssetModManager::is_animated_custom_cursor(&cfg));
            assert!(AssetModManager::should_use_cursor_overlay(&cfg, false));
            AssetModManager::apply_cursor_theme(&ver, &cfg).unwrap();

            // Normal -> 1x1 [0,0,0,0]
            let (nw, nh, nrgba) =
                AssetModManager::decode_png_rgba(&fs::read(km.join("ArrowCursor.png")).unwrap()).unwrap();
            assert_eq!((nw, nh, nrgba), (1, 1, vec![0, 0, 0, 0]));

            // Hover -> 4x4 A=2 green tag [0, 255, 0, 2]
            let (hw, hh, hrgba) =
                AssetModManager::decode_png_rgba(&fs::read(tex.join("DragCursor.png")).unwrap()).unwrap();
            assert_eq!((hw, hh), (4, 4));
            assert_eq!(&hrgba[0..4], &[0, 255, 0, 2]);

            // Unconfigured Grab -> 1x1 transparent (prevents hand ghosting while Normal uses overlay)
            let (gw, gh, grgba) =
                AssetModManager::decode_png_rgba(&fs::read(dd.join("ActivatedCursor.png")).unwrap()).unwrap();
            assert_eq!((gw, gh, grgba), (1, 1, vec![0, 0, 0, 0]));

            // Unconfigured IBeam -> stays vanilla
            assert_eq!(fs::read(km.join("IBeamCursor.png")).unwrap(), vanilla_ibeam);

            // Configured ShiftLock -> 4x4 A=2 cyan tag [0, 255, 255, 2]
            let (sw, sh, srgba) =
                AssetModManager::decode_png_rgba(&fs::read(tex.join("MouseLockedCursor.png")).unwrap()).unwrap();
            assert_eq!((sw, sh), (4, 4));
            assert_eq!(&srgba[0..4], &[0, 255, 255, 2]);
        }

        // 3. Reset to Default -> EVERY role restored cleanly & created DragCursor.png removed
        cfg.cursor_theme = CursorTheme::Default;
        AssetModManager::apply_cursor_theme(&ver, &cfg).unwrap();
        assert_eq!(fs::read(km.join("ArrowCursor.png")).unwrap(), vanilla_arrow);
        assert_eq!(fs::read(dd.join("HoverCursor.png")).unwrap(), vanilla_hover);
        assert_eq!(fs::read(dd.join("ActivatedCursor.png")).unwrap(), vanilla_grab);
        assert_eq!(fs::read(km.join("IBeamCursor.png")).unwrap(), vanilla_ibeam);
        assert_eq!(fs::read(tex.join("MouseLockedCursor.png")).unwrap(), vanilla_shiftlock);
        assert!(!tex.join("DragCursor.png").exists());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_classic_2013_and_high_contrast_cursor_themes_apply_and_restore() {
        let base = std::env::temp_dir().join(format!(
            "oxidestrap_test_classic_2013_cursors_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let ver = base.join("version-test");
        let km = ver
            .join("content")
            .join("textures")
            .join("Cursors")
            .join("KeyboardMouse");
        fs::create_dir_all(&km).unwrap();

        let vanilla_arrow = b"VANILLA_ARROW_2026".to_vec();
        let vanilla_far = b"VANILLA_FAR_2026".to_vec();
        fs::write(km.join("ArrowCursor.png"), &vanilla_arrow).unwrap();
        fs::write(km.join("ArrowFarCursor.png"), &vanilla_far).unwrap();

        let mut cfg = AppConfig::default();
        cfg.cursor_theme = CursorTheme::Classic2013;
        AssetModManager::apply_cursor_theme(&ver, &cfg).unwrap();
        assert_eq!(
            fs::read(km.join("ArrowCursor.png")).unwrap(),
            crate::assets::CURSOR_2013_ARROW_PNG
        );
        assert_eq!(
            fs::read(km.join("ArrowFarCursor.png")).unwrap(),
            crate::assets::CURSOR_2013_ARROW_FAR_PNG
        );
        let (asset_2013, label_2013) =
            AssetModManager::load_cursor_asset_for_preview_role(&cfg, CursorRole::Normal).unwrap();
        assert_eq!((asset_2013.frames[0].width, asset_2013.frames[0].height), (64, 64));
        assert!(label_2013.contains("2013-2021"));

        cfg.cursor_theme = CursorTheme::Classic2013HighContrast;
        AssetModManager::apply_cursor_theme(&ver, &cfg).unwrap();
        assert_eq!(
            fs::read(km.join("ArrowCursor.png")).unwrap(),
            crate::assets::CURSOR_2013_HC_ARROW_PNG
        );
        assert_eq!(
            fs::read(km.join("ArrowFarCursor.png")).unwrap(),
            crate::assets::CURSOR_2013_HC_ARROW_FAR_PNG
        );
        let (asset_hc, label_hc) =
            AssetModManager::load_cursor_asset_for_preview_role(&cfg, CursorRole::Normal).unwrap();
        assert_eq!((asset_hc.frames[0].width, asset_hc.frames[0].height), (64, 64));
        assert!(label_hc.contains("High-Contrast"));

        cfg.cursor_theme = CursorTheme::Default;
        AssetModManager::apply_cursor_theme(&ver, &cfg).unwrap();
        assert_eq!(fs::read(km.join("ArrowCursor.png")).unwrap(), vanilla_arrow);
        assert_eq!(fs::read(km.join("ArrowFarCursor.png")).unwrap(), vanilla_far);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_incremental_mod_sync_skips_unchanged_and_resyncs_on_edit_reorder_or_missing_target() {
        let guard = TestOxideDirGuard::new("incremental_mod_sync");
        let packs_dir = Paths::mod_packs_dir();

        let alpha_tex = packs_dir.join("Alpha").join("content").join("textures");
        let beta_tex = packs_dir.join("Beta").join("content").join("textures");
        let loose_tex = Paths::mods_dir().join("content").join("textures");
        fs::create_dir_all(&alpha_tex).unwrap();
        fs::create_dir_all(&beta_tex).unwrap();
        fs::create_dir_all(&loose_tex).unwrap();

        let alpha_sky = alpha_tex.join("sky.png");
        let beta_sky = beta_tex.join("sky.png");
        let alpha_added = alpha_tex.join("alpha_added.png");
        let loose_hud = loose_tex.join("loose_hud.png");
        fs::write(&alpha_sky, b"ALPHA_SKY_V1").unwrap();
        fs::write(&beta_sky, b"BETA_SKY_V1").unwrap();
        fs::write(&alpha_added, b"ALPHA_ADDED_V1").unwrap();
        fs::write(&loose_hud, b"LOOSE_HUD_V1").unwrap();

        let version_dir = guard.root.join("version_inc");
        let ver_tex = version_dir.join("content").join("textures");
        fs::create_dir_all(&ver_tex).unwrap();
        let dst_sky = ver_tex.join("sky.png");
        let dst_added = ver_tex.join("alpha_added.png");
        let dst_loose = ver_tex.join("loose_hud.png");
        fs::write(&dst_sky, b"VANILLA_SKY").unwrap();

        let mut cfg = AppConfig::default();
        cfg.mod_pack_order = vec!["Alpha".to_string(), "Beta".to_string()];

        // 1. Initial deploy writes files, vanilla backup, and fingerprinted manifest
        AssetModManager::apply_mods(&version_dir, &cfg).unwrap();
        assert_eq!(fs::read(&dst_sky).unwrap(), b"ALPHA_SKY_V1");
        assert_eq!(fs::read(&dst_added).unwrap(), b"ALPHA_ADDED_V1");
        assert_eq!(fs::read(&dst_loose).unwrap(), b"LOOSE_HUD_V1");

        let manifest_path = version_dir.join(".oxidestrap_mod_manifest.json");
        let backup_sky = version_dir
            .join(".oxidestrap_vanilla_backup")
            .join("textures")
            .join("sky.png");
        let manifest_1: ModDeployManifest =
            serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
        assert!(
            manifest_1.mod_fingerprint.is_some(),
            "manifest must store deterministic mod_fingerprint"
        );
        assert_eq!(
            manifest_1.deployed_sizes.get("textures/sky.png").copied(),
            Some(b"ALPHA_SKY_V1".len() as u64)
        );

        let mtime_sky_1 = fs::metadata(&dst_sky).unwrap().modified().unwrap();
        let mtime_added_1 = fs::metadata(&dst_added).unwrap().modified().unwrap();
        let mtime_manifest_1 = fs::metadata(&manifest_path).unwrap().modified().unwrap();
        let mtime_backup_1 = fs::metadata(&backup_sky).unwrap().modified().unwrap();

        std::thread::sleep(std::time::Duration::from_millis(30));

        // 2. Unchanged second apply must take incremental fast-path (skip restore, re-backup, re-copy, manifest rewrite)
        AssetModManager::apply_mods(&version_dir, &cfg).unwrap();
        assert_eq!(fs::metadata(&dst_sky).unwrap().modified().unwrap(), mtime_sky_1);
        assert_eq!(fs::metadata(&dst_added).unwrap().modified().unwrap(), mtime_added_1);
        assert_eq!(fs::metadata(&manifest_path).unwrap().modified().unwrap(), mtime_manifest_1);
        assert_eq!(fs::metadata(&backup_sky).unwrap().modified().unwrap(), mtime_backup_1);

        // 3. Editing a pack file immediately changes fingerprint and re-syncs
        std::thread::sleep(std::time::Duration::from_millis(30));
        fs::write(&alpha_sky, b"ALPHA_SKY_V2_UPDATED").unwrap();
        AssetModManager::apply_mods(&version_dir, &cfg).unwrap();
        assert_eq!(fs::read(&dst_sky).unwrap(), b"ALPHA_SKY_V2_UPDATED");
        let manifest_2: ModDeployManifest =
            serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
        assert_ne!(manifest_2.mod_fingerprint, manifest_1.mod_fingerprint);

        // 4. Reordering packs (Beta -> Alpha) immediately changes fingerprint and flips winner
        cfg.mod_pack_order = vec!["Beta".to_string(), "Alpha".to_string()];
        AssetModManager::apply_mods(&version_dir, &cfg).unwrap();
        assert_eq!(fs::read(&dst_sky).unwrap(), b"BETA_SKY_V1");
        let manifest_3: ModDeployManifest =
            serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
        assert_ne!(manifest_3.mod_fingerprint, manifest_2.mod_fingerprint);

        // 5. Deleting a deployed target file invalidates fast-path and restores the mod file
        fs::remove_file(&dst_added).unwrap();
        assert!(!dst_added.exists());
        AssetModManager::apply_mods(&version_dir, &cfg).unwrap();
        assert_eq!(fs::read(&dst_added).unwrap(), b"ALPHA_ADDED_V1");

        // 6. Legacy manifest without mod_fingerprint falls through and upgrades cleanly
        let legacy_json = serde_json::json!({
            "overwritten": manifest_3.overwritten,
            "added": manifest_3.added,
        });
        fs::write(&manifest_path, serde_json::to_string_pretty(&legacy_json).unwrap()).unwrap();
        AssetModManager::apply_mods(&version_dir, &cfg).unwrap();
        let upgraded: ModDeployManifest =
            serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
        assert_eq!(upgraded.mod_fingerprint, manifest_3.mod_fingerprint);
        assert_eq!(fs::read(&dst_sky).unwrap(), b"BETA_SKY_V1");

        // 7. Disabling all packs & removing loose mods cleanly restores vanilla and removes manifest
        cfg.disabled_mod_packs = vec!["Alpha".to_string(), "Beta".to_string()];
        fs::remove_file(&loose_hud).unwrap();
        AssetModManager::apply_mods(&version_dir, &cfg).unwrap();
        assert_eq!(fs::read(&dst_sky).unwrap(), b"VANILLA_SKY");
        assert!(!dst_added.exists());
        assert!(!dst_loose.exists());
        assert!(!manifest_path.exists());
    }

    #[test]
    fn test_streaming_file_and_slice_equality_multichunk() {
        let dir = std::env::temp_dir().join(format!(
            "oxidestrap_stream_eq_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let empty_a = dir.join("empty_a.bin");
        let empty_b = dir.join("empty_b.bin");
        fs::write(&empty_a, b"").unwrap();
        fs::write(&empty_b, b"").unwrap();
        assert!(files_equal_streaming(&empty_a, &empty_b).unwrap());
        assert!(file_equals_slice_streaming(&empty_a, b"").unwrap());
        assert!(!file_equals_slice_streaming(&empty_a, b"x").unwrap());

        // > 140 KB payload exercises multiple 64 KB chunks
        let mut payload: Vec<u8> = (0..(150 * 1024)).map(|i| (i % 251) as u8).collect();
        let file_a = dir.join("a.bin");
        let file_b = dir.join("b.bin");
        fs::write(&file_a, &payload).unwrap();
        fs::write(&file_b, &payload).unwrap();
        assert!(files_equal_streaming(&file_a, &file_b).unwrap());
        assert!(file_equals_slice_streaming(&file_a, &payload).unwrap());

        // Single-byte mismatch past the second 64 KB chunk boundary
        payload[140 * 1024] ^= 0xFF;
        fs::write(&file_b, &payload).unwrap();
        assert!(!files_equal_streaming(&file_a, &file_b).unwrap());
        assert!(!file_equals_slice_streaming(&file_a, &payload).unwrap());

        // Different lengths
        payload.push(0x42);
        fs::write(&file_b, &payload).unwrap();
        assert!(!files_equal_streaming(&file_a, &file_b).unwrap());
        assert!(!file_equals_slice_streaming(&file_a, &payload).unwrap());

        // Missing file returns Err
        assert!(files_equal_streaming(&file_a, &dir.join("missing.bin")).is_err());
        assert!(file_equals_slice_streaming(&dir.join("missing.bin"), b"abc").is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_streaming_pack_extraction_limits_staging_cleanup_and_bounded_copy() {
        let dir = std::env::temp_dir().join(format!(
            "oxidestrap_pack_stream_limit_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let staging_path = dir.join("staging_limit_test");
        {
            let _guard = PackStagingGuard::new(staging_path.clone()).unwrap();
            let mut copy_buf = vec![0u8; 4096];
            let data = vec![0xABu8; 10_000];
            let mut total = 0u64;

            // Single entry exceeds max_entry_bytes (5_000)
            let err = extract_zip_entry_streaming_bounded(
                &mut std::io::Cursor::new(&data),
                &staging_path.join("too_big.bin"),
                Path::new("too_big.bin"),
                &mut copy_buf,
                5_000,
                50_000,
                &mut total,
            )
            .unwrap_err();
            assert!(err.contains("exceeded size limit"));

            // Cumulative entries exceed max_total_bytes (12_000)
            total = 0;
            extract_zip_entry_streaming_bounded(
                &mut std::io::Cursor::new(&data[..7_000]),
                &staging_path.join("part1.bin"),
                Path::new("part1.bin"),
                &mut copy_buf,
                10_000,
                12_000,
                &mut total,
            )
            .unwrap();
            let err2 = extract_zip_entry_streaming_bounded(
                &mut std::io::Cursor::new(&data[..7_000]),
                &staging_path.join("part2.bin"),
                Path::new("part2.bin"),
                &mut copy_buf,
                10_000,
                12_000,
                &mut total,
            )
            .unwrap_err();
            assert!(err2.contains("total uncompressed size limit"));
        }
        // PackStagingGuard must have deleted staging_path on error drop
        assert!(!staging_path.exists());

        // Verify bounded copy pool for >= 8 files (4-worker std::thread::scope)
        let src_dir = dir.join("src_12");
        let dst_dir = dir.join("dst_12");
        fs::create_dir_all(&src_dir).unwrap();
        for i in 0..12 {
            fs::write(src_dir.join(format!("asset_{}.txt", i)), format!("payload_{}", i)).unwrap();
        }
        AssetModManager::copy_recursive_parallel(&src_dir, &dst_dir, &AppConfig::default()).unwrap();
        for i in 0..12 {
            assert_eq!(
                fs::read_to_string(dst_dir.join(format!("asset_{}.txt", i))).unwrap(),
                format!("payload_{}", i)
            );
        }

        // Verify header-only is_slot_animated on static PNG vs animated 2-frame GIF
        let png_path = dir.join("static.png");
        fs::write(&png_path, crate::assets::CURSOR_2006_ARROW_PNG).unwrap();
        let mut slot = CursorSlotConfig::default();
        slot.path = Some(png_path.to_string_lossy().to_string());
        assert!(!AssetModManager::is_slot_animated(&slot));

        let gif_path = dir.join("anim.gif");
        {
            use image::codecs::gif::GifEncoder;
            use image::{Delay, Frame, RgbaImage};
            let mut gif_bytes = Vec::new();
            {
                let mut enc = GifEncoder::new(&mut gif_bytes);
                let img1 = RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]));
                let img2 = RgbaImage::from_pixel(4, 4, image::Rgba([0, 255, 0, 255]));
                enc.encode_frame(Frame::from_parts(img1, 0, 0, Delay::from_numer_denom_ms(50, 1)))
                    .unwrap();
                enc.encode_frame(Frame::from_parts(img2, 0, 0, Delay::from_numer_denom_ms(50, 1)))
                    .unwrap();
            }
            fs::write(&gif_path, gif_bytes).unwrap();
        }
        slot.path = Some(gif_path.to_string_lossy().to_string());
        assert!(AssetModManager::is_slot_animated(&slot));

        let _ = fs::remove_dir_all(&dir);
    }
}

