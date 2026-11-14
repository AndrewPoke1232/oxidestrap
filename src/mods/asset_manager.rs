use std::fs;
use std::path::{Path, PathBuf};
use crate::config::{AppConfig, FontTheme, Paths};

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
        Self::clean_corrupt_placeholders();
        Ok(())
    }

    /// Returns true if either a custom sound theme or font theme is selected in configuration
    #[allow(dead_code)]
    pub fn has_theme_mods(config: &AppConfig) -> bool {
        config.font_theme != FontTheme::Default
            || config.sound_theme != crate::config::SoundTheme::Default
    }

    /// Returns true if either a custom sound theme, font theme, or loose mod files are active
    #[allow(dead_code)]
    pub fn has_active_mods(config: &AppConfig) -> bool {
        Self::has_theme_mods(config) || Self::has_custom_mod_files()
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

        // 2. Mirror user asset files from OxideStrap mods directory FIRST
        let source_content = Paths::mods_dir().join("content");
        if source_content.exists() && Self::has_custom_mod_files() {
            let target_content = version_dir.join("content");
            Self::copy_recursive_parallel(&source_content, &target_content, config)?;
        }

        // 3. Apply or restore font theme
        let _ = Self::apply_font_theme(version_dir, config);

        // 4. Apply or restore sound theme (applied AFTER loose mod copying so explicit sound themes
        // like Minecraft or ClassicOof unconditionally overwrite any loose files)
        let _ = Self::apply_sound_theme(version_dir, config);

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
}

