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
const MAX_MOD_WALK_DEPTH: usize = 32;
const FINGERPRINT_FULL_HASH_LIMIT: u64 = 4 * 1024 * 1024;
const FINGERPRINT_SAMPLE_BYTES: usize = 4096;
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

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct DeployedFileMeta {
    src: String,
    size: u64,
    mtime_secs: u64,
    mtime_nanos: u32,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme_fingerprint: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub deployed_sources: BTreeMap<String, DeployedFileMeta>,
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
    fn extract_size_and_mtime(meta: &fs::Metadata) -> (u64, u64, u32) {
        let (secs, nanos) = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| (d.as_secs(), d.subsec_nanos()))
            .unwrap_or((0, 0));
        (meta.len(), secs, nanos)
    }

    fn is_death_sound_filename(name: &str) -> bool {
        name.eq_ignore_ascii_case("ouch.ogg")
            || name.eq_ignore_ascii_case("oof.ogg")
            || name.eq_ignore_ascii_case("ouch.mp3")
            || name.eq_ignore_ascii_case("death.ogg")
    }

    fn font_theme_discriminant(theme: &FontTheme) -> u8 {
        match theme {
            FontTheme::Default => 0,
            FontTheme::ComicSans => 1,
            FontTheme::SegoeUI => 2,
            FontTheme::Consolas => 3,
            FontTheme::Arial => 4,
            FontTheme::Impact => 5,
            FontTheme::TrebuchetMS => 6,
            FontTheme::Tahoma => 7,
            FontTheme::Verdana => 8,
            FontTheme::Minecraft => 9,
            FontTheme::Custom => 10,
        }
    }

    fn sound_theme_discriminant(theme: &crate::config::SoundTheme) -> u8 {
        match theme {
            crate::config::SoundTheme::Default => 0,
            crate::config::SoundTheme::ClassicOof => 1,
            crate::config::SoundTheme::Minecraft => 2,
            crate::config::SoundTheme::Custom => 3,
        }
    }

    fn cursor_theme_discriminant(theme: &CursorTheme) -> u8 {
        match theme {
            CursorTheme::Default => 0,
            CursorTheme::Classic2006 => 1,
            CursorTheme::Classic2013 => 2,
            CursorTheme::Classic2013HighContrast => 3,
            CursorTheme::Crosshair => 4,
            CursorTheme::Custom => 5,
        }
    }

    fn cursor_hotspot_mode_discriminant(mode: crate::config::CursorHotspotMode) -> u8 {
        match mode {
            crate::config::CursorHotspotMode::Auto => 0,
            crate::config::CursorHotspotMode::TopLeft => 1,
            crate::config::CursorHotspotMode::Center => 2,
            crate::config::CursorHotspotMode::Custom => 3,
        }
    }

    /// Pure read-only font source path resolution (zero writes) for O(stat) theme fingerprinting.
    fn resolve_font_source_path_readonly(config: &AppConfig) -> Option<PathBuf> {
        match config.font_theme {
            FontTheme::Default => None,
            FontTheme::ComicSans => Some(PathBuf::from(r"C:\Windows\Fonts\comic.ttf")),
            FontTheme::SegoeUI => Some(PathBuf::from(r"C:\Windows\Fonts\segoeui.ttf")),
            FontTheme::Consolas => Some(PathBuf::from(r"C:\Windows\Fonts\consola.ttf")),
            FontTheme::Arial => Some(PathBuf::from(r"C:\Windows\Fonts\arial.ttf")),
            FontTheme::Impact => Some(PathBuf::from(r"C:\Windows\Fonts\impact.ttf")),
            FontTheme::TrebuchetMS => Some(PathBuf::from(r"C:\Windows\Fonts\trebuc.ttf")),
            FontTheme::Tahoma => Some(PathBuf::from(r"C:\Windows\Fonts\tahoma.ttf")),
            FontTheme::Verdana => Some(PathBuf::from(r"C:\Windows\Fonts\verdana.ttf")),
            FontTheme::Minecraft => Some(Paths::oxidestrap_dir().join("fonts").join("Minecraft.otf")),
            FontTheme::Custom => config.custom_font_path.as_deref().map(PathBuf::from),
        }
    }

    /// Feeds a fast content hash of `path` into `hasher`: full SHA-256 bytes for files `<= 4 MiB`,
    /// or head 4 KB + tail 4 KB sample for larger files so same-size/same-mtime edits are always detected.
    fn hash_file_content_fast(hasher: &mut sha2::Sha256, path: &Path, len: u64) {
        use sha2::Digest;
        let Ok(mut file) = fs::File::open(path) else {
            hasher.update([0u8]);
            return;
        };
        hasher.update([1u8]);
        if len == 0 {
            return;
        }
        if len <= FINGERPRINT_FULL_HASH_LIMIT {
            let mut buf = [0u8; 8192];
            let mut remaining = len;
            while remaining > 0 {
                let to_read = (remaining as usize).min(buf.len());
                match file.read(&mut buf[..to_read]) {
                    Ok(0) => break,
                    Ok(n) => {
                        hasher.update(&buf[..n]);
                        remaining = remaining.saturating_sub(n as u64);
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        } else {
            let mut head = [0u8; FINGERPRINT_SAMPLE_BYTES];
            if let Ok(n) = read_chunk_full_or_eof(&mut file, &mut head) {
                hasher.update(&head[..n]);
            }
            if file
                .seek(SeekFrom::Start(len.saturating_sub(FINGERPRINT_SAMPLE_BYTES as u64)))
                .is_ok()
            {
                let mut tail = [0u8; FINGERPRINT_SAMPLE_BYTES];
                if let Ok(n) = read_chunk_full_or_eof(&mut file, &mut tail) {
                    hasher.update(&tail[..n]);
                }
            }
        }
    }

    /// Reads a cursor file up to `MAX_CURSOR_FILE_BYTES` via `File::open` + `.take(MAX + 1)`
    /// so oversized or growing files never cause unbounded allocations.
    fn read_bounded_cursor_file(path: &Path) -> Result<Vec<u8>, String> {
        let max_bytes = crate::mods::cursor_decoder::MAX_CURSOR_FILE_BYTES as u64;
        let meta = fs::metadata(path)
            .map_err(|e| format!("Could not inspect cursor file: {}", e))?;
        if !meta.is_file() {
            return Err("Selected cursor path is not a file.".to_string());
        }
        if meta.len() > max_bytes {
            return Err(format!(
                "Cursor file exceeds {} MB safety limit.",
                max_bytes / (1024 * 1024)
            ));
        }
        let file = fs::File::open(path)
            .map_err(|e| format!("Could not open cursor file: {}", e))?;
        let mut bytes = Vec::with_capacity((meta.len() as usize).min(256 * 1024));
        file.take(max_bytes + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("Could not read cursor file: {}", e))?;
        if bytes.len() as u64 > max_bytes {
            return Err(format!(
                "Cursor file exceeds {} MB safety limit.",
                max_bytes / (1024 * 1024)
            ));
        }
        Ok(bytes)
    }

    /// Two-layer vanilla backup lookup (Modpack -> Theme): if a theme already backed up true vanilla
    /// bytes for `content_rel`, returns that theme backup path so `.oxidestrap_vanilla_backup` never
    /// snapshots already-themed bytes.
    fn find_existing_theme_backup_for_content_rel(
        version_dir: &Path,
        rel: &Path,
    ) -> Option<PathBuf> {
        let mut comps = rel.components();
        let first = match comps.next()? {
            Component::Normal(s) => s.to_string_lossy().to_ascii_lowercase(),
            _ => return None,
        };
        let rest = comps.as_path();
        if first == "fonts" {
            let candidate = version_dir
                .join("content")
                .join("fonts")
                .join(".vanilla_backup")
                .join(rest);
            if candidate.is_file() {
                return Some(candidate);
            }
        } else if first == "sounds" {
            let candidate = version_dir
                .join("content")
                .join("sounds")
                .join(".vanilla_backup")
                .join(rest);
            if candidate.is_file() {
                return Some(candidate);
            }
        } else if first == "textures" {
            let tex_sub = rest.to_string_lossy().replace('\\', "/");
            let cursors_bak_dir = version_dir
                .join("content")
                .join("textures")
                .join("Cursors")
                .join("KeyboardMouse")
                .join(".backup_cursors");
            for (_, role_rel, bak_name, _) in Self::ROLE_CURSOR_TARGETS {
                if role_rel.eq_ignore_ascii_case(&tex_sub) {
                    let candidate = cursors_bak_dir.join(bak_name);
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
        None
    }

    /// Two-layer vanilla backup lookup (Theme -> Modpack): if `.oxidestrap_vanilla_backup/` already
    /// holds the true vanilla file for `content_rel`, returns it so theme backups never snapshot
    /// modpack-overwritten bytes.
    fn find_existing_manifest_backup_for_content_rel(
        version_dir: &Path,
        content_rel: &str,
    ) -> Option<PathBuf> {
        let candidate = version_dir
            .join(".oxidestrap_vanilla_backup")
            .join(content_rel);
        if candidate.is_file() {
            Some(candidate)
        } else {
            None
        }
    }

    fn hash_opt_file_stat(hasher: &mut sha2::Sha256, path: &Path) {
        use sha2::Digest;
        if let Ok(meta) = fs::metadata(path) {
            if meta.is_file() {
                let (len, secs, nanos) = Self::extract_size_and_mtime(&meta);
                hasher.update([1u8]);
                hasher.update(len.to_le_bytes());
                hasher.update(secs.to_le_bytes());
                hasher.update(nanos.to_le_bytes());
                Self::hash_file_content_fast(hasher, path, len);
                return;
            }
        }
        hasher.update([0u8]);
    }

    fn has_active_theme_for_dir(config: &AppConfig, is_studio_dir: bool) -> bool {
        if is_studio_dir && !config.apply_mods_to_studio {
            return config.monitor_hz_cursor_overlay;
        }
        config.font_theme != FontTheme::Default
            || config.sound_theme != crate::config::SoundTheme::Default
            || config.cursor_theme != CursorTheme::Default
            || (is_studio_dir && config.monitor_hz_cursor_overlay)
    }

    /// Computes a deterministic SHA-256 fingerprint across font, sound, and cursor
    /// configuration, source file metadata + fast content hash, and target Roblox file state.
    pub fn compute_theme_fingerprint(
        version_dir: &Path,
        config: &AppConfig,
        is_studio_dir: bool,
    ) -> String {
        use sha2::{Digest, Sha256};
        use std::fmt::Write;

        let mut hasher = Sha256::new();
        hasher.update(b"oxidestrap-theme-fp-v2\0");
        hasher.update([is_studio_dir as u8, config.apply_mods_to_studio as u8]);

        // 1. Font theme config + source stat + target stats (9 fonts & 2 family JSONs)
        hasher.update(b"F\0");
        hasher.update([Self::font_theme_discriminant(&config.font_theme)]);
        hasher.update(config.custom_font_path.as_deref().unwrap_or("").as_bytes());
        hasher.update(b"\0");
        if let Some(src_path) = Self::resolve_font_source_path_readonly(config) {
            Self::hash_opt_file_stat(&mut hasher, &src_path);
        } else {
            hasher.update([0u8]);
        }
        let fonts_dir = version_dir.join("content").join("fonts");
        if fonts_dir.is_dir() {
            hasher.update([1u8]);
            hasher.update([fonts_dir.join(".vanilla_backup").exists() as u8]);
            for file_name in Self::TARGET_FONT_FILES {
                Self::hash_opt_file_stat(&mut hasher, &fonts_dir.join(file_name));
            }
            let families_dir = fonts_dir.join("families");
            Self::hash_opt_file_stat(&mut hasher, &families_dir.join("BuilderSans.json"));
            Self::hash_opt_file_stat(&mut hasher, &families_dir.join("SourceSansPro.json"));
        } else {
            hasher.update([0u8]);
        }

        // 2. Sound theme config + source stat + target stats & backup presence
        hasher.update(b"S\0");
        hasher.update([Self::sound_theme_discriminant(&config.sound_theme)]);
        hasher.update(config.custom_sound_path.as_deref().unwrap_or("").as_bytes());
        hasher.update(b"\0");
        if config.sound_theme == crate::config::SoundTheme::Custom {
            if let Some(ref p) = config.custom_sound_path {
                Self::hash_opt_file_stat(&mut hasher, Path::new(p));
            } else {
                hasher.update([0u8]);
            }
        }
        let sounds_dir = version_dir.join("content").join("sounds");
        if sounds_dir.is_dir() {
            hasher.update([1u8]);
            hasher.update([sounds_dir.join(".vanilla_backup").exists() as u8]);
            Self::hash_opt_file_stat(&mut hasher, &sounds_dir.join("ouch.ogg"));
            Self::hash_opt_file_stat(&mut hasher, &sounds_dir.join("oof.ogg"));
            Self::hash_opt_file_stat(&mut hasher, &sounds_dir.join("death.ogg"));
            Self::hash_opt_file_stat(&mut hasher, &sounds_dir.join("ouch.mp3"));
        } else {
            hasher.update([0u8]);
        }

        // 3. Cursor theme config + per-role source stats + cursor_maker_spec + target stats & backup presence
        hasher.update(b"C\0");
        hasher.update([Self::cursor_theme_discriminant(&config.cursor_theme)]);
        hasher.update([config.monitor_hz_cursor_overlay as u8]);
        hasher.update([is_studio_dir as u8]);
        hasher.update(config.custom_cursor_path.as_deref().unwrap_or("").as_bytes());
        hasher.update(b"\0");
        hasher.update(
            config
                .active_custom_cursor_theme_id
                .as_deref()
                .unwrap_or("")
                .as_bytes(),
        );
        hasher.update(b"\0");
        if config.cursor_theme == CursorTheme::Custom {
            for role in CursorRole::ALL {
                hasher.update([role.as_index() as u8]);
                if let Some(slot) = config.effective_cursor_slot(role) {
                    hasher.update([1u8]);
                    hasher.update(slot.path.as_deref().unwrap_or("").as_bytes());
                    hasher.update(b"\0");
                    if let Some(resolved) = slot.resolve_path() {
                        hasher.update([1u8]);
                        hasher.update(resolved.to_string_lossy().as_bytes());
                        hasher.update(b"\0");
                        Self::hash_opt_file_stat(&mut hasher, &resolved);
                    } else {
                        hasher.update([0u8]);
                    }
                    hasher.update((slot.frame_index as u64).to_le_bytes());
                    hasher.update([Self::cursor_hotspot_mode_discriminant(slot.hotspot_mode)]);
                    hasher.update(slot.hotspot_x.to_bits().to_le_bytes());
                    hasher.update(slot.hotspot_y.to_bits().to_le_bytes());
                    hasher.update(slot.size_px.to_le_bytes());
                } else {
                    hasher.update([0u8]);
                }
            }
            if let Ok(spec_bytes) = serde_json::to_vec(&config.cursor_maker_spec) {
                hasher.update((spec_bytes.len() as u64).to_le_bytes());
                hasher.update(&spec_bytes);
            }
        }
        let textures_dir = version_dir.join("content").join("textures");
        let cursors_dir = textures_dir.join("Cursors").join("KeyboardMouse");
        if cursors_dir.is_dir() {
            hasher.update([1u8]);
            hasher.update([cursors_dir.join(".backup_cursors").exists() as u8]);
            for (_, rel_path, _, _) in Self::ROLE_CURSOR_TARGETS {
                Self::hash_opt_file_stat(&mut hasher, &textures_dir.join(rel_path));
            }
        } else {
            hasher.update([0u8]);
        }

        let digest = hasher.finalize();
        let mut hex = String::with_capacity(64);
        for b in digest {
            let _ = write!(&mut hex, "{:02x}", b);
        }
        hex
    }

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
            // Restore vanilla fonts if backup exists; delete .vanilla_backup ONLY when every restore succeeds
            if backup_dir.exists() {
                let mut all_restored = true;
                let mut first_err: Option<std::io::Error> = None;
                let mut copy_if_changed = |src: &Path, dst: &Path| {
                    if !files_equal_streaming(src, dst).unwrap_or(false) {
                        let _ = Self::clear_readonly_if_set(dst);
                        match fs::copy(src, dst) {
                            Ok(_) => {
                                let _ = Self::clear_readonly_if_set(dst);
                            }
                            Err(e) => {
                                all_restored = false;
                                if first_err.is_none() {
                                    first_err = Some(e);
                                }
                            }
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
                if all_restored {
                    let _ = fs::remove_dir_all(&backup_dir);
                } else if let Some(err) = first_err {
                    return Err(err);
                }
            }
            return Ok(());
        }

        if let Some(font_source) = Self::resolve_font_source(config) {
            // 1. Create vanilla backup before first modification if not already backed up
            // (checking .oxidestrap_vanilla_backup first so two-layer deploys never snapshot modded fonts)
            if !backup_dir.exists() {
                fs::create_dir_all(&backup_dir)?;
                let backup_families = backup_dir.join("families");
                let _ = fs::create_dir_all(&backup_families);

                for file_name in Self::TARGET_FONT_FILES {
                    let manifest_bak = Self::find_existing_manifest_backup_for_content_rel(
                        version_dir,
                        &format!("fonts/{}", file_name),
                    );
                    let src_file = manifest_bak.unwrap_or_else(|| fonts_dir.join(file_name));
                    if src_file.is_file() {
                        let backup_dst = backup_dir.join(file_name);
                        if fs::copy(&src_file, &backup_dst).is_ok() {
                            let _ = Self::clear_readonly_if_set(&backup_dst);
                        }
                    }
                }
                if families_dir.exists() {
                    let bs_src = Self::find_existing_manifest_backup_for_content_rel(
                        version_dir,
                        "fonts/families/BuilderSans.json",
                    )
                    .unwrap_or_else(|| families_dir.join("BuilderSans.json"));
                    if bs_src.is_file() {
                        let backup_dst = backup_families.join("BuilderSans.json");
                        if fs::copy(&bs_src, &backup_dst).is_ok() {
                            let _ = Self::clear_readonly_if_set(&backup_dst);
                        }
                    }
                    let ssp_src = Self::find_existing_manifest_backup_for_content_rel(
                        version_dir,
                        "fonts/families/SourceSansPro.json",
                    )
                    .unwrap_or_else(|| families_dir.join("SourceSansPro.json"));
                    if ssp_src.is_file() {
                        let backup_dst = backup_families.join("SourceSansPro.json");
                        if fs::copy(&ssp_src, &backup_dst).is_ok() {
                            let _ = Self::clear_readonly_if_set(&backup_dst);
                        }
                    }
                }
            }

            // 2. Overwrite target font files only when length/bytes differ (propagating write failures)
            for file_name in Self::TARGET_FONT_FILES {
                let dst_path = fonts_dir.join(file_name);
                if !files_equal_streaming(&font_source, &dst_path).unwrap_or(false) {
                    let _ = Self::clear_readonly_if_set(&dst_path);
                    fs::copy(&font_source, &dst_path)?;
                    let _ = Self::clear_readonly_if_set(&dst_path);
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
                        let _ = Self::clear_readonly_if_set(&bs_target);
                        fs::write(&bs_target, serialized)?;
                    }
                }
                if let Ok(serialized) = serde_json::to_string_pretty(&source_sans_manifest) {
                    let ssp_target = families_dir.join("SourceSansPro.json");
                    if fs::read_to_string(&ssp_target).ok().as_deref() != Some(serialized.as_str()) {
                        let _ = Self::clear_readonly_if_set(&ssp_target);
                        fs::write(&ssp_target, serialized)?;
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

    /// Zero-open fast-guarded placeholder check reusing already-fetched `fs::Metadata`.
    /// Sound files (`ouch.ogg`/`oof.ogg`/`ouch.mp3`) `< 1000` B immediately return `true` without opening.
    /// Any normal file `> 256` B (or sound `>= 4096` B) returns `false` with ZERO `CreateFileW`/`ReadFile` calls.
    pub fn is_corrupt_placeholder_with_meta(path: &Path, meta: &fs::Metadata) -> bool {
        if !meta.is_file() {
            return false;
        }
        let name = path.file_name().and_then(|f| f.to_str()).unwrap_or("");
        let is_sound = name.eq_ignore_ascii_case("ouch.ogg")
            || name.eq_ignore_ascii_case("oof.ogg")
            || name.eq_ignore_ascii_case("ouch.mp3");
        let len = meta.len();
        if is_sound && len < 1000 {
            return true;
        }
        if len < 15 || (len > 256 && (!is_sound || len >= 4096)) {
            return false;
        }
        if let Ok(mut f) = fs::File::open(path) {
            let mut buf = [0u8; 64];
            if let Ok(n) = f.read(&mut buf) {
                if n >= 15 && buf[..n].windows(11).any(|w| w == b"Placeholder") {
                    return true;
                }
            }
        }
        false
    }

    /// Checks if a file is a corrupt dummy placeholder (e.g. sound files < 1000 bytes or matching placeholder signature)
    pub fn is_corrupt_placeholder(path: &Path) -> bool {
        match fs::metadata(path) {
            Ok(meta) => Self::is_corrupt_placeholder_with_meta(path, &meta),
            Err(_) => false,
        }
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
        // Validate custom_sound_path BEFORE mutating any sound files or backups
        let validated_custom_sound: Option<PathBuf> =
            if config.sound_theme == crate::config::SoundTheme::Custom {
                let Some(path_str) = config
                    .custom_sound_path
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    return Ok(());
                };
                let custom_p = PathBuf::from(path_str);
                if !custom_p.is_file() || Self::is_corrupt_placeholder(&custom_p) {
                    return Ok(());
                }
                Some(custom_p)
            } else {
                None
            };

        let sounds_dir = version_dir.join("content").join("sounds");
        if !sounds_dir.exists() {
            if config.sound_theme == crate::config::SoundTheme::Default {
                return Ok(());
            }
            fs::create_dir_all(&sounds_dir)?;
        }

        let ouch_target = sounds_dir.join("ouch.ogg");
        let oof_target = sounds_dir.join("oof.ogg");
        let ouch_mp3 = sounds_dir.join("ouch.mp3");
        let death_ogg = sounds_dir.join("death.ogg");

        let backup_dir = sounds_dir.join(".vanilla_backup");

        // Fast-exit on Default sound theme when no backup exists and vanilla ouch.ogg is already intact:
        // zero 64 KB streaming buffers and never overwrites Roblox's own vanilla audio.
        if config.sound_theme == crate::config::SoundTheme::Default && !backup_dir.exists() {
            if let Ok(meta) = fs::metadata(&ouch_target) {
                if meta.is_file()
                    && meta.len() >= 1000
                    && !Self::is_corrupt_placeholder_with_meta(&ouch_target, &meta)
                {
                    return Ok(());
                }
            }
        }

        let backup_ouch = backup_dir.join("ouch.ogg");
        let backup_oof = backup_dir.join("oof.ogg");
        let backup_death = backup_dir.join("death.ogg");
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
            // Restore vanilla death sounds; delete .vanilla_backup ONLY when every restore succeeds
            let mut all_restored = true;
            let mut first_err: Option<std::io::Error> = None;
            let mut record_res = |res: std::io::Result<()>| {
                if let Err(e) = res {
                    all_restored = false;
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
            };

            // 1. ouch.ogg (Modern Puff)
            if backup_ouch.is_file() && !Self::is_corrupt_placeholder(&backup_ouch) {
                record_res(safe_copy(&backup_ouch, &ouch_target));
            } else {
                record_res(safe_write(&ouch_target, Self::SOUND_DEFAULT_PUFF));
            }

            // 2. oof.ogg (Vanilla classic oof included in content-sounds.zip)
            if backup_oof.is_file() && !Self::is_corrupt_placeholder(&backup_oof) {
                record_res(safe_copy(&backup_oof, &oof_target));
            } else if oof_target.exists() {
                record_res(safe_write(&oof_target, Self::SOUND_CLASSIC_OOF));
            }

            // 3. Restore death.ogg if it was backed up
            if backup_death.is_file() && !Self::is_corrupt_placeholder(&backup_death) {
                record_res(safe_copy(&backup_death, &death_ogg));
            }

            // 4. Restore ouch.mp3 if it was backed up
            if backup_ouch_mp3.is_file() {
                record_res(safe_copy(&backup_ouch_mp3, &ouch_mp3));
            }

            if all_restored {
                let _ = fs::remove_dir_all(&backup_dir);
            } else if let Some(err) = first_err {
                return Err(err);
            }
            return Ok(());
        }

        // Create backup of vanilla sounds before first modification if valid (checking
        // .oxidestrap_vanilla_backup first so two-layer deploys never snapshot modded sounds)
        fs::create_dir_all(&backup_dir)?;
        if !backup_ouch.exists() || Self::is_corrupt_placeholder(&backup_ouch) {
            let ouch_src = Self::find_existing_manifest_backup_for_content_rel(
                version_dir,
                "sounds/ouch.ogg",
            )
            .unwrap_or_else(|| ouch_target.clone());
            if ouch_src.is_file()
                && !Self::is_corrupt_placeholder(&ouch_src)
                && !file_equals_slice_streaming(&ouch_src, Self::SOUND_MINECRAFT_HURT)
                    .unwrap_or(false)
                && !file_equals_slice_streaming(&ouch_src, Self::SOUND_CLASSIC_OOF)
                    .unwrap_or(false)
            {
                let _ = safe_copy(&ouch_src, &backup_ouch);
            } else {
                // If existing ouch was missing, placeholder, or already modded, back up authentic modern puff
                let _ = safe_write(&backup_ouch, Self::SOUND_DEFAULT_PUFF);
            }
        }
        if !backup_oof.exists() || Self::is_corrupt_placeholder(&backup_oof) {
            let oof_src = Self::find_existing_manifest_backup_for_content_rel(
                version_dir,
                "sounds/oof.ogg",
            )
            .unwrap_or_else(|| oof_target.clone());
            if oof_src.is_file()
                && !Self::is_corrupt_placeholder(&oof_src)
                && !file_equals_slice_streaming(&oof_src, Self::SOUND_MINECRAFT_HURT)
                    .unwrap_or(false)
            {
                let _ = safe_copy(&oof_src, &backup_oof);
            } else {
                let _ = safe_write(&backup_oof, Self::SOUND_CLASSIC_OOF);
            }
        }
        if !backup_death.exists() || Self::is_corrupt_placeholder(&backup_death) {
            let death_src = Self::find_existing_manifest_backup_for_content_rel(
                version_dir,
                "sounds/death.ogg",
            )
            .unwrap_or_else(|| death_ogg.clone());
            if death_src.is_file() && !Self::is_corrupt_placeholder(&death_src) {
                let _ = safe_copy(&death_src, &backup_death);
            }
        }
        if ouch_mp3.is_file() && !backup_ouch_mp3.exists() {
            let mp3_src = Self::find_existing_manifest_backup_for_content_rel(
                version_dir,
                "sounds/ouch.mp3",
            )
            .unwrap_or_else(|| ouch_mp3.clone());
            // Delete ouch.mp3 ONLY after its backup copy succeeds!
            if safe_copy(&mp3_src, &backup_ouch_mp3).is_ok() {
                let _ = fs::remove_file(&ouch_mp3);
            }
        }

        // Overwrite both ouch.ogg and oof.ogg (and death.ogg if present) with the chosen sound theme
        match config.sound_theme {
            crate::config::SoundTheme::Default => {}
            crate::config::SoundTheme::ClassicOof => {
                safe_write(&ouch_target, Self::SOUND_CLASSIC_OOF)?;
                safe_write(&oof_target, Self::SOUND_CLASSIC_OOF)?;
                if death_ogg.exists() {
                    safe_write(&death_ogg, Self::SOUND_CLASSIC_OOF)?;
                }
            }
            crate::config::SoundTheme::Minecraft => {
                safe_write(&ouch_target, Self::SOUND_MINECRAFT_HURT)?;
                safe_write(&oof_target, Self::SOUND_MINECRAFT_HURT)?;
                if death_ogg.exists() {
                    safe_write(&death_ogg, Self::SOUND_MINECRAFT_HURT)?;
                }
            }
            crate::config::SoundTheme::Custom => {
                if let Some(custom_p) = validated_custom_sound {
                    safe_copy(&custom_p, &ouch_target)?;
                    safe_copy(&custom_p, &oof_target)?;
                    if death_ogg.exists() {
                        safe_copy(&custom_p, &death_ogg)?;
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

    fn crosshair_png_bytes() -> &'static [u8] {
        static CROSSHAIR_PNG_CACHE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
        CROSSHAIR_PNG_CACHE
            .get_or_init(|| {
                let (w, h, rgba) = Self::generate_builtin_cursor_rgba(&CursorTheme::Crosshair)
                    .unwrap_or((64, 64, vec![0; 64 * 64 * 4]));
                Self::encode_rgba_png(w, h, &rgba)
            })
            .as_slice()
    }

    /// Generates RGBA PNG bytes for built-in cursor presets.
    #[allow(dead_code)]
    pub fn generate_builtin_cursor_png(theme: &CursorTheme) -> Option<Vec<u8>> {
        match theme {
            CursorTheme::Classic2006 => Some(crate::assets::CURSOR_2006_ARROW_PNG.to_vec()),
            CursorTheme::Classic2013 => Some(crate::assets::CURSOR_2013_ARROW_PNG.to_vec()),
            CursorTheme::Classic2013HighContrast => {
                Some(crate::assets::CURSOR_2013_HC_ARROW_PNG.to_vec())
            }
            CursorTheme::Crosshair => Some(Self::crosshair_png_bytes().to_vec()),
            CursorTheme::Default | CursorTheme::Custom => None,
        }
    }

    /// Decodes a PNG image file into `(width, height, rgba_bytes)` with strict bounded `image::Limits`.
    pub fn decode_png_rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
        let max_dim = crate::mods::cursor_decoder::MAX_CURSOR_SINGLE_DIM;
        let mut reader = image::ImageReader::with_format(
            std::io::Cursor::new(bytes),
            image::ImageFormat::Png,
        );
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(max_dim);
        limits.max_image_height = Some(max_dim);
        limits.max_alloc = Some(crate::mods::cursor_decoder::MAX_CURSOR_ANIM_RGBA_BYTES as u64);
        reader.limits(limits);

        let img = reader
            .decode()
            .map_err(|e| format!("Invalid PNG cursor image: {}", e))?;
        let rgba = img.to_rgba8();
        let (w, h) = rgba.dimensions();
        if w == 0 || h == 0 || w > max_dim || h > max_dim {
            return Err("PNG image dimensions out of safe bounds.".to_string());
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
        let bytes = Self::read_bounded_cursor_file(&path)?;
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
    /// For Roblox Studio (`is_studio == true`), the overlay is strictly controlled by
    /// `config.monitor_hz_cursor_overlay` and NEVER falls through to Player's animated cursor setting.
    pub fn should_use_cursor_overlay(config: &AppConfig, is_studio: bool) -> bool {
        if is_studio {
            config.monitor_hz_cursor_overlay
        } else {
            Self::is_animated_custom_cursor(config)
        }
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

    /// Backs up a single Roblox cursor file once (checking `.oxidestrap_vanilla_backup` first to
    /// prevent two-layer cross-corruption) and writes `payload`, propagating I/O write failures.
    fn write_role_cursor_target(
        textures_dir: &Path,
        backup_dir: &Path,
        rel_path: &str,
        bak_name: &str,
        create_if_missing: bool,
        payload: &[u8],
    ) -> std::io::Result<()> {
        let target = textures_dir.join(rel_path);
        let bak = backup_dir.join(bak_name);
        let created_marker = backup_dir.join(format!(".created_{}", bak_name));
        if target.is_file() {
            fs::create_dir_all(backup_dir)?;
            if !bak.exists() && !created_marker.exists() {
                let vanilla_src = textures_dir
                    .parent()
                    .and_then(|p| p.parent())
                    .and_then(|vdir| {
                        Self::find_existing_manifest_backup_for_content_rel(
                            vdir,
                            &format!("textures/{}", rel_path),
                        )
                    })
                    .unwrap_or_else(|| target.clone());
                fs::copy(&vanilla_src, &bak)?;
                let _ = Self::clear_readonly_if_set(&bak);
            }
            if !file_equals_slice_streaming(&target, payload).unwrap_or(false) {
                let _ = Self::clear_readonly_if_set(&target);
                fs::write(&target, payload)?;
            }
        } else if create_if_missing {
            fs::create_dir_all(backup_dir)?;
            if !bak.exists() && !created_marker.exists() {
                fs::write(&created_marker, b"1")?;
            }
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            if !file_equals_slice_streaming(&target, payload).unwrap_or(false) {
                let _ = Self::clear_readonly_if_set(&target);
                fs::write(&target, payload)?;
            }
        }
        Ok(())
    }

    /// Restores a single Roblox cursor file from `.backup_cursors/` or removes it if we created it.
    /// Checks streaming equality BEFORE copying so already-vanilla cursors perform ZERO disk writes.
    /// Returns `true` when the target is cleanly restored (or no backup existed for it).
    fn restore_role_cursor_target(
        textures_dir: &Path,
        backup_dir: &Path,
        rel_path: &str,
        bak_name: &str,
    ) -> bool {
        if !backup_dir.exists() {
            return true;
        }
        let target = textures_dir.join(rel_path);
        let bak = backup_dir.join(bak_name);
        let created_marker = backup_dir.join(format!(".created_{}", bak_name));
        if bak.is_file() {
            if files_equal_streaming(&bak, &target).unwrap_or(false) {
                return true;
            }
            let _ = Self::clear_readonly_if_set(&target);
            if fs::copy(&bak, &target).is_ok() {
                let _ = Self::clear_readonly_if_set(&target);
                true
            } else {
                false
            }
        } else if created_marker.is_file() {
            let mut removed_ok = true;
            if target.is_file() {
                let _ = Self::clear_readonly_if_set(&target);
                if fs::remove_file(&target).is_err() {
                    removed_ok = false;
                }
            }
            if removed_ok {
                let _ = fs::remove_file(&created_marker);
            }
            removed_ok
        } else {
            true
        }
    }

    fn apply_payload_to_role(
        textures_dir: &Path,
        backup_dir: &Path,
        role: CursorRole,
        payload: Option<&[u8]>,
    ) -> std::io::Result<bool> {
        let mut all_restored = true;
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
                )?;
            } else if !Self::restore_role_cursor_target(textures_dir, backup_dir, rel_path, bak_name)
            {
                all_restored = false;
            }
        }
        Ok(all_restored)
    }

    fn baked_cursor_cache_key(
        source_path: &Path,
        meta: &fs::Metadata,
        slot: &CursorSlotConfig,
    ) -> String {
        use sha2::{Digest, Sha256};
        use std::fmt::Write;

        let (len, mtime_secs, mtime_nanos) = Self::extract_size_and_mtime(meta);
        let mut hasher = Sha256::new();
        hasher.update(b"oxidestrap-baked-cursor-v2\0");
        hasher.update(source_path.to_string_lossy().as_bytes());
        hasher.update(b"\0");
        hasher.update(len.to_le_bytes());
        hasher.update(mtime_secs.to_le_bytes());
        hasher.update(mtime_nanos.to_le_bytes());
        Self::hash_file_content_fast(&mut hasher, source_path, len);
        hasher.update((slot.frame_index as u64).to_le_bytes());
        hasher.update([Self::cursor_hotspot_mode_discriminant(slot.hotspot_mode)]);
        hasher.update(slot.hotspot_x.to_bits().to_le_bytes());
        hasher.update(slot.hotspot_y.to_bits().to_le_bytes());
        hasher.update(slot.size_px.to_le_bytes());
        let digest = hasher.finalize();
        let mut hex = String::with_capacity(64);
        for b in digest {
            let _ = write!(&mut hex, "{:02x}", b);
        }
        hex
    }

    fn bake_static_slot_png(slot: &CursorSlotConfig) -> Option<Vec<u8>> {
        let path = slot.resolve_path()?;
        let meta = fs::metadata(&path).ok()?;
        if !meta.is_file() || meta.len() > crate::mods::cursor_decoder::MAX_CURSOR_FILE_BYTES as u64 {
            return None;
        }
        let cache_dir = Paths::oxidestrap_dir().join("cache").join("cursors");
        let cache_key = Self::baked_cursor_cache_key(&path, &meta, slot);
        let cache_file = cache_dir.join(format!("{}.png", cache_key));

        if let Ok(cached) = fs::read(&cache_file) {
            if cached.len() >= 8 && &cached[..8] == b"\x89PNG\r\n\x1a\n" {
                return Some(cached);
            }
        }

        let bytes = Self::read_bounded_cursor_file(&path).ok()?;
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

        if fs::create_dir_all(&cache_dir).is_ok() {
            let seq = PACK_STAGING_SEQ.fetch_add(1, Ordering::Relaxed);
            let tmp = cache_dir.join(format!("{}.tmp.{}.{}", cache_key, std::process::id(), seq));
            if fs::write(&tmp, &baked_png).is_ok() {
                if fs::rename(&tmp, &cache_file).is_err() {
                    let _ = fs::remove_file(&tmp);
                }
            }
        }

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
        let should_use_transparent_overlay = Self::should_use_cursor_overlay(config, is_studio_dir);

        // 1-stat fast-exit when Default cursor is selected without overlay and no backups linger.
        if config.cursor_theme == CursorTheme::Default
            && !should_use_transparent_overlay
            && !backup_dir.exists()
        {
            return Ok(());
        }

        // External Win32 Cursor Overlay (Studio Monitor-Hz mode OR animated .ani/.gif in any role):
        // Write 1x1 transparent PNG for Normal (and unconfigured Hover/Grab so Roblox's default
        // hand never conflicts), 4x4 A=2 role-tag PNGs for configured Hover/Grab/IBeam/ShiftLock
        // slots so the Win32 overlay switches sprites live, and restore vanilla for unconfigured
        // IBeam/ShiftLock slots so native text & vanilla ShiftLock stay crisp.
        if should_use_transparent_overlay {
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
                    )?;
                } else {
                    Self::apply_payload_to_role(
                        &textures_dir,
                        &backup_dir,
                        CursorRole::Normal,
                        None,
                    )?;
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
                        )?;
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
                        )?;
                    } else {
                        Self::apply_payload_to_role(&textures_dir, &backup_dir, role, None)?;
                    }
                }
                return Ok(());
            }
        }

        // Static / Vanilla mode:
        if config.cursor_theme == CursorTheme::Default {
            let mut all_restored = true;
            for role in CursorRole::ALL {
                if !Self::apply_payload_to_role(&textures_dir, &backup_dir, role, None)? {
                    all_restored = false;
                }
            }
            if all_restored && backup_dir.exists() {
                let _ = fs::remove_dir_all(&backup_dir);
            } else if !all_restored {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::Other,
                    "Failed to restore one or more vanilla cursor files",
                ));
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
                )?;
                Self::write_role_cursor_target(
                    &textures_dir,
                    &backup_dir,
                    "Cursors/KeyboardMouse/ArrowFarCursor.png",
                    "ArrowFarCursor.png",
                    false,
                    crate::assets::CURSOR_2006_ARROW_FAR_PNG,
                )?;
                for role in [
                    CursorRole::Hover,
                    CursorRole::Grab,
                    CursorRole::IBeam,
                    CursorRole::ShiftLock,
                ] {
                    Self::apply_payload_to_role(&textures_dir, &backup_dir, role, None)?;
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
                )?;
                Self::write_role_cursor_target(
                    &textures_dir,
                    &backup_dir,
                    "Cursors/KeyboardMouse/ArrowFarCursor.png",
                    "ArrowFarCursor.png",
                    false,
                    crate::assets::CURSOR_2013_ARROW_FAR_PNG,
                )?;
                for role in [
                    CursorRole::Hover,
                    CursorRole::Grab,
                    CursorRole::IBeam,
                    CursorRole::ShiftLock,
                ] {
                    Self::apply_payload_to_role(&textures_dir, &backup_dir, role, None)?;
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
                )?;
                Self::write_role_cursor_target(
                    &textures_dir,
                    &backup_dir,
                    "Cursors/KeyboardMouse/ArrowFarCursor.png",
                    "ArrowFarCursor.png",
                    false,
                    crate::assets::CURSOR_2013_HC_ARROW_FAR_PNG,
                )?;
                for role in [
                    CursorRole::Hover,
                    CursorRole::Grab,
                    CursorRole::IBeam,
                    CursorRole::ShiftLock,
                ] {
                    Self::apply_payload_to_role(&textures_dir, &backup_dir, role, None)?;
                }
            }
            CursorTheme::Crosshair => {
                let payload = Self::crosshair_png_bytes();
                Self::apply_payload_to_role(
                    &textures_dir,
                    &backup_dir,
                    CursorRole::Normal,
                    Some(payload),
                )?;
                for role in [
                    CursorRole::Hover,
                    CursorRole::Grab,
                    CursorRole::IBeam,
                    CursorRole::ShiftLock,
                ] {
                    Self::apply_payload_to_role(&textures_dir, &backup_dir, role, None)?;
                }
            }
            CursorTheme::Custom => {
                let mut any_modded = false;
                let mut all_restored = true;
                for role in CursorRole::ALL {
                    let baked = config
                        .effective_cursor_slot(role)
                        .as_ref()
                        .and_then(Self::bake_static_slot_png);
                    if baked.is_some() {
                        any_modded = true;
                    }
                    if !Self::apply_payload_to_role(
                        &textures_dir,
                        &backup_dir,
                        role,
                        baked.as_deref(),
                    )? {
                        all_restored = false;
                    }
                }
                if !any_modded && all_restored && backup_dir.exists() {
                    let _ = fs::remove_dir_all(&backup_dir);
                }
            }
            CursorTheme::Default => {}
        }
        Ok(())
    }

    /// Synchronizes cursor theme & overlay transparent PNGs for a single Studio directory.
    /// Applies the Monitor-Hz overlay when `monitor_hz_cursor_overlay` is enabled, or static cursor
    /// mods when `apply_mods_to_studio` is enabled with a non-default cursor theme; otherwise
    /// unconditionally restores Studio's vanilla cursor textures on disk.
    pub fn sync_studio_cursor_overlay(studio_dir: &Path, config: &AppConfig) -> std::io::Result<()> {
        if config.monitor_hz_cursor_overlay
            || (config.apply_mods_to_studio && config.cursor_theme != CursorTheme::Default)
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

    fn has_dot_prefixed_segment(rel: &Path) -> bool {
        rel.components().any(|c| match c {
            Component::Normal(seg) => seg.to_string_lossy().starts_with('.'),
            _ => false,
        })
    }

    fn collect_pack_rel_paths(
        root: &Path,
        cur: &Path,
        out: &mut Vec<String>,
        total_bytes: &mut u64,
    ) {
        Self::collect_pack_rel_paths_bounded(root, cur, 0, out, total_bytes);
    }

    fn collect_pack_rel_paths_bounded(
        root: &Path,
        cur: &Path,
        depth: usize,
        out: &mut Vec<String>,
        total_bytes: &mut u64,
    ) {
        if depth >= MAX_MOD_WALK_DEPTH
            || crate::backup::BackupManager::is_symlink_or_reparse_point(cur)
        {
            return;
        }
        if let Ok(entries) = fs::read_dir(cur) {
            for entry in entries.flatten() {
                let fname = entry.file_name().to_string_lossy().to_string();
                if fname.starts_with('.') {
                    continue;
                }
                let p = entry.path();
                if crate::backup::BackupManager::is_symlink_or_reparse_point(&p) {
                    continue;
                }
                let Ok(meta) = fs::symlink_metadata(&p) else {
                    continue;
                };
                if meta.is_dir() {
                    Self::collect_pack_rel_paths_bounded(root, &p, depth + 1, out, total_bytes);
                } else if meta.is_file() && !Self::is_corrupt_placeholder_with_meta(&p, &meta) {
                    *total_bytes = total_bytes.saturating_add(meta.len());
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
        if crate::backup::BackupManager::is_symlink_or_reparse_point(pack_dir) {
            return;
        }
        let content_dir = pack_dir.join("content");
        if content_dir.is_dir()
            && !crate::backup::BackupManager::is_symlink_or_reparse_point(&content_dir)
        {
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
                    if crate::backup::BackupManager::is_symlink_or_reparse_point(&p) {
                        continue;
                    }
                    let Ok(meta) = fs::symlink_metadata(&p) else {
                        continue;
                    };
                    if meta.is_dir() {
                        Self::collect_pack_rel_paths(pack_dir, &p, rel_paths, total_bytes);
                    } else if meta.is_file() && !Self::is_corrupt_placeholder_with_meta(&p, &meta) {
                        *total_bytes = total_bytes.saturating_add(meta.len());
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

            if Self::is_ignored_pack_junk(&validated_rel) {
                continue;
            }
            if Self::has_dot_prefixed_segment(&validated_rel) {
                return Err(format!(
                    "Hidden or dot-prefixed path segment blocked in mod archive: '{}'",
                    raw_name
                ));
            }
            if !is_dir {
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
        Self::collect_import_dir_files_bounded(root, cur, 0, out, total_bytes)
    }

    fn collect_import_dir_files_bounded(
        root: &Path,
        cur: &Path,
        depth: usize,
        out: &mut Vec<(PathBuf, PathBuf)>,
        total_bytes: &mut u64,
    ) -> Result<(), String> {
        if depth >= MAX_MOD_WALK_DEPTH
            || crate::backup::BackupManager::is_symlink_or_reparse_point(cur)
        {
            return Ok(());
        }
        let entries = fs::read_dir(cur)
            .map_err(|e| format!("Failed to read directory '{}': {}", cur.display(), e))?;
        for entry in entries.flatten() {
            let path = entry.path();
            if crate::backup::BackupManager::is_symlink_or_reparse_point(&path) {
                continue;
            }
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
                Self::collect_import_dir_files_bounded(root, &path, depth + 1, out, total_bytes)?;
            } else if meta.is_file() {
                let rel = path
                    .strip_prefix(root)
                    .map_err(|_| format!("Invalid relative path for '{}'", path.display()))?;
                if Self::is_ignored_pack_junk(rel) {
                    continue;
                }
                if Self::has_dot_prefixed_segment(rel) {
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
        Self::dir_has_files_bounded(dir, 0)
    }

    fn dir_has_files_bounded(dir: &Path, depth: usize) -> bool {
        if depth >= MAX_MOD_WALK_DEPTH
            || crate::backup::BackupManager::is_symlink_or_reparse_point(dir)
        {
            return false;
        }
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let fname = entry.file_name().to_string_lossy().to_string();
                if fname.starts_with('.') {
                    continue;
                }
                let path = entry.path();
                if crate::backup::BackupManager::is_symlink_or_reparse_point(&path) {
                    continue;
                }
                let Ok(meta) = fs::symlink_metadata(&path) else {
                    continue;
                };
                if meta.is_file() {
                    if Self::is_corrupt_placeholder_with_meta(&path, &meta) {
                        continue;
                    }
                    return true;
                } else if meta.is_dir() && Self::dir_has_files_bounded(&path, depth + 1) {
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

    fn collect_deploy_entries_dir(
        src: &Path,
        dst: &Path,
        target_content: &Path,
        config: &AppConfig,
        out: &mut Vec<CollectedDeployFile>,
    ) -> std::io::Result<()> {
        Self::collect_deploy_entries_dir_bounded(src, dst, target_content, config, 0, out)
    }

    fn collect_deploy_entries_dir_bounded(
        src: &Path,
        dst: &Path,
        target_content: &Path,
        config: &AppConfig,
        depth: usize,
        out: &mut Vec<CollectedDeployFile>,
    ) -> std::io::Result<()> {
        if depth >= MAX_MOD_WALK_DEPTH
            || crate::backup::BackupManager::is_symlink_or_reparse_point(src)
        {
            return Ok(());
        }
        let mut dir_entries: Vec<(std::ffi::OsString, PathBuf, fs::Metadata)> = Vec::new();
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            let name_os = entry.file_name();
            if name_os.to_string_lossy().starts_with('.') {
                continue;
            }
            let path = entry.path();
            if crate::backup::BackupManager::is_symlink_or_reparse_point(&path) {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            dir_entries.push((name_os, path, meta));
        }
        dir_entries.sort_by(|a, b| a.0.to_string_lossy().cmp(&b.0.to_string_lossy()));

        for (name_os, path, meta) in dir_entries {
            let dest_path = dst.join(&name_os);
            if meta.is_dir() {
                Self::collect_deploy_entries_dir_bounded(
                    &path,
                    &dest_path,
                    target_content,
                    config,
                    depth + 1,
                    out,
                )?;
            } else if meta.is_file()
                && !Self::is_corrupt_placeholder_with_meta(&path, &meta)
                && !Self::is_protected_binary_path(&dest_path)
            {
                if config.sound_theme != crate::config::SoundTheme::Default {
                    let file_name = name_os.to_str().unwrap_or("");
                    if Self::is_death_sound_filename(file_name) {
                        continue;
                    }
                }
                if let Ok(rel) = dest_path.strip_prefix(target_content) {
                    if Self::has_dot_prefixed_segment(rel) {
                        continue;
                    }
                    let rel_str = rel.to_string_lossy().replace('\\', "/");
                    let (size, mtime_secs, mtime_nanos) = Self::extract_size_and_mtime(&meta);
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

    fn collect_deploy_entries_recursive(
        src: &Path,
        dst: &Path,
        target_content: &Path,
        config: &AppConfig,
        out: &mut Vec<CollectedDeployFile>,
    ) -> std::io::Result<()> {
        if crate::backup::BackupManager::is_symlink_or_reparse_point(src) {
            return Ok(());
        }
        let meta = match fs::symlink_metadata(src) {
            Ok(m) => m,
            Err(_) => return Ok(()),
        };
        if !meta.is_dir() {
            if meta.is_file()
                && !Self::is_corrupt_placeholder_with_meta(src, &meta)
                && !Self::is_protected_binary_path(dst)
            {
                if config.sound_theme != crate::config::SoundTheme::Default {
                    let file_name = src.file_name().and_then(|f| f.to_str()).unwrap_or("");
                    if Self::is_death_sound_filename(file_name) {
                        return Ok(());
                    }
                }
                if let Ok(rel) = dst.strip_prefix(target_content) {
                    if Self::has_dot_prefixed_segment(rel) {
                        return Ok(());
                    }
                    let rel_str = rel.to_string_lossy().replace('\\', "/");
                    let (size, mtime_secs, mtime_nanos) = Self::extract_size_and_mtime(&meta);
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

        Self::collect_deploy_entries_dir(src, dst, target_content, config, out)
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
                    || fname == "families/buildersans.json"
                    || fname == "families/sourcesanspro.json"
                {
                    return true;
                }
            }
        }
        if config.cursor_theme != CursorTheme::Default || config.monitor_hz_cursor_overlay {
            if rel_lower.starts_with("textures/cursors/")
                || rel_lower == "textures/dragcursor.png"
                || rel_lower == "textures/advcursor-openedhand.png"
                || rel_lower == "textures/advclosed-hand.png"
                || rel_lower == "textures/ibeamcursor.png"
                || rel_lower == "textures/mouselockedcursor.png"
            {
                return true;
            }
        }
        false
    }

    fn is_any_theme_target_rel(rel_lower: &str) -> bool {
        rel_lower.starts_with("fonts/")
            || rel_lower == "sounds/ouch.ogg"
            || rel_lower == "sounds/oof.ogg"
            || rel_lower == "sounds/ouch.mp3"
            || rel_lower == "sounds/death.ogg"
            || rel_lower.starts_with("textures/cursors/")
            || rel_lower == "textures/dragcursor.png"
            || rel_lower == "textures/advcursor-openedhand.png"
            || rel_lower == "textures/advclosed-hand.png"
            || rel_lower == "textures/ibeamcursor.png"
            || rel_lower == "textures/mouselockedcursor.png"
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

    fn collect_enabled_packs_entries(
        enabled_pack_dirs: Vec<(String, PathBuf)>,
        target_content: &Path,
        config: &AppConfig,
    ) -> std::io::Result<Vec<(String, Vec<CollectedDeployFile>)>> {
        if enabled_pack_dirs.len() < 2 {
            let mut active_packs = Vec::with_capacity(enabled_pack_dirs.len());
            for (pack_name, pack_path) in enabled_pack_dirs {
                let files = Self::collect_pack_deploy_entries(&pack_path, target_content, config)?;
                if !files.is_empty() {
                    active_packs.push((pack_name, files));
                }
            }
            return Ok(active_packs);
        }

        // Parallel scan across 2+ packs (capped at 4 workers), then rebuild in exact priority order.
        let workers = enabled_pack_dirs.len().min(4);
        let next = AtomicUsize::new(0);
        let aborted = AtomicBool::new(false);
        let results: Vec<Mutex<Option<std::io::Result<Vec<CollectedDeployFile>>>>> = (0
            ..enabled_pack_dirs.len())
            .map(|_| Mutex::new(None))
            .collect();

        std::thread::scope(|s| {
            for _ in 0..workers {
                let next_ref = &next;
                let aborted_ref = &aborted;
                let dirs_ref = &enabled_pack_dirs;
                let results_ref = &results;
                s.spawn(move || loop {
                    if aborted_ref.load(Ordering::Acquire) {
                        break;
                    }
                    let idx = next_ref.fetch_add(1, Ordering::Relaxed);
                    if idx >= dirs_ref.len() {
                        break;
                    }
                    let res =
                        Self::collect_pack_deploy_entries(&dirs_ref[idx].1, target_content, config);
                    if res.is_err() {
                        aborted_ref.store(true, Ordering::Release);
                    }
                    if let Ok(mut slot) = results_ref[idx].lock() {
                        *slot = Some(res);
                    }
                });
            }
        });

        let mut active_packs = Vec::with_capacity(enabled_pack_dirs.len());
        for ((pack_name, _), slot) in enabled_pack_dirs.into_iter().zip(results.into_iter()) {
            let Some(res) = slot.into_inner().ok().flatten() else {
                continue;
            };
            let files = res?;
            if !files.is_empty() {
                active_packs.push((pack_name, files));
            }
        }
        Ok(active_packs)
    }

    pub fn apply_mods(version_dir: &Path, config: &AppConfig) -> std::io::Result<()> {
        let is_studio_dir = version_dir.join("RobloxStudioBeta.exe").exists();
        if is_studio_dir && !config.apply_mods_to_studio {
            // Isolate Studio from Player mods: strip any previously deployed Studio mods/themes,
            // then honor monitor_hz_cursor_overlay via sync_studio_cursor_overlay.
            let has_studio_mod_artifacts = version_dir.join(".oxidestrap_mod_manifest.json").is_file()
                || version_dir.join(".oxidestrap_vanilla_backup").exists()
                || version_dir.join("content").join("fonts").join(".vanilla_backup").exists()
                || version_dir.join("content").join("sounds").join(".vanilla_backup").exists()
                || version_dir
                    .join("content")
                    .join("textures")
                    .join("Cursors")
                    .join("KeyboardMouse")
                    .join(".backup_cursors")
                    .exists();
            if has_studio_mod_artifacts {
                Self::strip_mods_for_safe_mode(version_dir)?;
            }
            Self::sync_studio_cursor_overlay(version_dir, config)?;
            return Ok(());
        }

        // 1. Purge any corrupt placeholders from mods directory
        Self::clean_corrupt_placeholders();

        let target_content = version_dir.join("content");
        let manifest_path = version_dir.join(".oxidestrap_mod_manifest.json");
        let vanilla_backup_dir = version_dir.join(".oxidestrap_vanilla_backup");

        // Single-pass scan of enabled mod packs (parallel for 2+ packs, preserving priority order)
        // and loose mods/content files
        let enabled_pack_dirs =
            Self::collect_enabled_mod_pack_dirs(&Paths::mod_packs_dir(), config);
        let active_packs =
            Self::collect_enabled_packs_entries(enabled_pack_dirs, &target_content, config)?;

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

        let existing_manifest_res: Option<std::io::Result<ModDeployManifest>> = if manifest_exists {
            Some(fs::read_to_string(&manifest_path).and_then(|raw| {
                serde_json::from_str::<ModDeployManifest>(&raw).map_err(|e| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!(
                            "Failed to parse mod deploy manifest {:?}: {}",
                            manifest_path, e
                        ),
                    )
                })
            }))
        } else {
            None
        };

        let mut final_manifest = ModDeployManifest::default();
        let mut mods_changed = false;
        let mut any_theme_file_touched_by_mods = false;

        if !has_any_mod_files {
            if manifest_exists {
                match existing_manifest_res {
                    Some(Ok(existing))
                        if existing.overwritten.is_empty() && existing.added.is_empty() =>
                    {
                        final_manifest = existing;
                        if final_manifest.mod_fingerprint.take().is_some()
                            || !final_manifest.deployed_sizes.is_empty()
                            || !final_manifest.deployed_sources.is_empty()
                        {
                            final_manifest.deployed_sizes.clear();
                            final_manifest.deployed_sources.clear();
                            mods_changed = true;
                        }
                    }
                    Some(Ok(existing)) => {
                        let prev_theme_fp = existing.theme_fingerprint.clone();
                        for rel in existing.overwritten.iter().chain(existing.added.iter()) {
                            if Self::is_any_theme_target_rel(&rel.to_ascii_lowercase()) {
                                any_theme_file_touched_by_mods = true;
                                break;
                            }
                        }
                        Self::restore_tracked_manifest_files(version_dir)?;
                        if !any_theme_file_touched_by_mods {
                            final_manifest.theme_fingerprint = prev_theme_fp;
                        }
                        mods_changed = true;
                    }
                    Some(Err(e)) => return Err(e),
                    None => {}
                }
            }
        } else {
            // Compute fingerprint BEFORE moving entries into winner-first desired_map
            let current_fp =
                Self::compute_active_mods_fingerprint(&active_packs, &loose_files, config);

            // Resolve single winning CollectedDeployFile per lowercased relative path in memory
            // (lowest priority pack -> highest priority pack -> loose mods/content/).
            let mut desired_map: BTreeMap<String, CollectedDeployFile> = BTreeMap::new();
            for (_, files) in active_packs.into_iter().rev() {
                for f in files {
                    desired_map.insert(f.rel_str.to_ascii_lowercase(), f);
                }
            }
            for f in loose_files {
                desired_map.insert(f.rel_str.to_ascii_lowercase(), f);
            }

            let expected_sizes_lower: BTreeMap<String, u64> = desired_map
                .iter()
                .map(|(k, f)| (k.clone(), f.size))
                .collect();

            let mut skipped_incremental = false;
            if let Some(Ok(ref existing)) = existing_manifest_res {
                if Self::verify_deployed_manifest_intact(
                    existing,
                    &current_fp,
                    &expected_sizes_lower,
                    &target_content,
                    &vanilla_backup_dir,
                    config,
                ) {
                    skipped_incremental = true;
                    final_manifest = existing.clone();
                }
            }

            if !skipped_incremental {
                let prev_manifest = match existing_manifest_res {
                    Some(Ok(m)) => m,
                    Some(Err(e)) => return Err(e),
                    None => ModDeployManifest::default(),
                };
                mods_changed = true;

                // Phase 1: Partition previous manifest entries into kept vs removed
                let mut kept_overwritten: Vec<String> = Vec::new();
                let mut kept_overwritten_lower: HashSet<String> = HashSet::new();
                let mut removed_overwritten: Vec<String> = Vec::new();
                for rel in &prev_manifest.overwritten {
                    let rel_lower = rel.to_ascii_lowercase();
                    if desired_map.contains_key(&rel_lower) {
                        if kept_overwritten_lower.insert(rel_lower) {
                            kept_overwritten.push(rel.clone());
                        }
                    } else {
                        removed_overwritten.push(rel.clone());
                    }
                }

                let mut kept_added: Vec<String> = Vec::new();
                let mut kept_added_lower: HashSet<String> = HashSet::new();
                let mut removed_added: Vec<String> = Vec::new();
                for rel in &prev_manifest.added {
                    let rel_lower = rel.to_ascii_lowercase();
                    if desired_map.contains_key(&rel_lower) {
                        if !kept_overwritten_lower.contains(&rel_lower)
                            && kept_added_lower.insert(rel_lower)
                        {
                            kept_added.push(rel.clone());
                        }
                    } else {
                        removed_added.push(rel.clone());
                    }
                }

                // Phase 2: Restore/remove ONLY files no longer in desired_map
                let mut restore_err: Option<std::io::Error> = None;
                for rel in &removed_overwritten {
                    let rel_lower = rel.to_ascii_lowercase();
                    let Some(rel_path) = Self::sanitize_rel_content_path(rel) else {
                        continue;
                    };
                    let backup_file = vanilla_backup_dir.join(&rel_path);
                    let dest_file = target_content.join(&rel_path);
                    if Self::is_protected_binary_path(&dest_file) {
                        continue;
                    }
                    if !backup_file.is_file() {
                        if kept_overwritten_lower.insert(rel_lower) {
                            kept_overwritten.push(rel.clone());
                        }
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
                    let restore_one = || -> std::io::Result<()> {
                        if let Some(parent) = dest_file.parent() {
                            fs::create_dir_all(parent)?;
                        }
                        if !files_equal_streaming(&backup_file, &dest_file).unwrap_or(false) {
                            Self::clear_readonly_if_set(&dest_file)?;
                            fs::copy(&backup_file, &dest_file)?;
                            let _ = Self::clear_readonly_if_set(&dest_file);
                        }
                        let _ = Self::clear_readonly_if_set(&backup_file);
                        let _ = fs::remove_file(&backup_file);
                        Self::prune_empty_parent_dirs(backup_file.parent(), &vanilla_backup_dir);
                        Ok(())
                    };
                    match restore_one() {
                        Ok(()) => {
                            if Self::is_any_theme_target_rel(&rel_lower) {
                                any_theme_file_touched_by_mods = true;
                            }
                        }
                        Err(e) => {
                            if kept_overwritten_lower.insert(rel_lower) {
                                kept_overwritten.push(rel.clone());
                            }
                            if restore_err.is_none() {
                                restore_err = Some(e);
                            }
                        }
                    }
                }

                for rel in &removed_added {
                    let rel_lower = rel.to_ascii_lowercase();
                    if let Some(rel_path) = Self::sanitize_rel_content_path(rel) {
                        let dest_file = target_content.join(&rel_path);
                        if dest_file.is_file() && !Self::is_protected_binary_path(&dest_file) {
                            let _ = Self::clear_readonly_if_set(&dest_file);
                            match fs::remove_file(&dest_file) {
                                Ok(()) => {
                                    Self::prune_empty_parent_dirs(
                                        dest_file.parent(),
                                        &target_content,
                                    );
                                    if Self::is_any_theme_target_rel(&rel_lower) {
                                        any_theme_file_touched_by_mods = true;
                                    }
                                }
                                Err(e) => {
                                    // Retain failed removal in final_manifest.added so it stays tracked
                                    if kept_added_lower.insert(rel_lower) {
                                        kept_added.push(rel.clone());
                                    }
                                    if restore_err.is_none() {
                                        restore_err = Some(e);
                                    }
                                }
                            }
                        }
                    }
                }

                final_manifest.overwritten = kept_overwritten;
                final_manifest.added = kept_added;
                final_manifest.theme_fingerprint = prev_manifest.theme_fingerprint.clone();

                if let Some(err) = restore_err {
                    if !final_manifest.overwritten.is_empty() || !final_manifest.added.is_empty() {
                        if let Ok(json) = serde_json::to_string_pretty(&final_manifest) {
                            let _ = crate::config::atomic_write_file(&manifest_path, &json);
                        }
                    }
                    return Err(err);
                }

                // Phase 3: Back up ONLY newly overwritten vanilla files (preserving existing backups)
                // and collect ONLY new/changed/missing/size-mismatched winners to copy.
                let mut pending_overwritten: Vec<String> = Vec::new();
                let mut pending_added: Vec<String> = Vec::new();
                let mut new_deployed_sources: BTreeMap<String, DeployedFileMeta> = BTreeMap::new();
                let mut to_copy: Vec<&CollectedDeployFile> = Vec::new();

                let mut backup_err: Option<std::io::Error> = None;
                for (rel_lower, winner) in &desired_map {
                    let new_meta = DeployedFileMeta {
                        src: winner.src.to_string_lossy().into_owned(),
                        size: winner.size,
                        mtime_secs: winner.mtime_secs,
                        mtime_nanos: winner.mtime_nanos,
                    };
                    let already_tracked = kept_overwritten_lower.contains(rel_lower)
                        || kept_added_lower.contains(rel_lower);

                    if !already_tracked {
                        if let Ok(rel) = winner.dst.strip_prefix(&target_content) {
                            if winner.dst.is_file() {
                                let backup_target = vanilla_backup_dir.join(rel);
                                if !backup_target.is_file() {
                                    let backup_one = || -> std::io::Result<()> {
                                        if let Some(parent) = backup_target.parent() {
                                            fs::create_dir_all(parent)?;
                                        }
                                        // Check if a theme backup already holds true vanilla bytes for this path
                                        // before copying from content/ so two-layer deploys never cross-corrupt backups.
                                        let vanilla_src =
                                            Self::find_existing_theme_backup_for_content_rel(
                                                version_dir,
                                                rel,
                                            )
                                            .unwrap_or_else(|| winner.dst.clone());
                                        fs::copy(&vanilla_src, &backup_target)?;
                                        Self::clear_readonly_if_set(&backup_target)?;
                                        Ok(())
                                    };
                                    if let Err(e) = backup_one() {
                                        backup_err = Some(e);
                                        break;
                                    }
                                }
                                pending_overwritten.push(winner.rel_str.clone());
                                kept_overwritten_lower.insert(rel_lower.clone());
                            } else {
                                pending_added.push(winner.rel_str.clone());
                                kept_added_lower.insert(rel_lower.clone());
                            }
                        }
                    }

                    let source_changed =
                        prev_manifest.deployed_sources.get(rel_lower) != Some(&new_meta);
                    let needs_copy = if !already_tracked || source_changed {
                        true
                    } else {
                        match fs::metadata(&winner.dst) {
                            Ok(dst_meta) if dst_meta.is_file() => {
                                !Self::is_theme_managed_content_rel(rel_lower, config)
                                    && dst_meta.len() != winner.size
                            }
                            _ => true,
                        }
                    };

                    if needs_copy {
                        if Self::is_any_theme_target_rel(rel_lower) {
                            any_theme_file_touched_by_mods = true;
                        }
                        to_copy.push(winner);
                    }
                    new_deployed_sources.insert(rel_lower.clone(), new_meta);
                }

                if let Some(err) = backup_err {
                    // Only persist existing tracked files if any were retained; do not record uncopied files
                    if !final_manifest.overwritten.is_empty() || !final_manifest.added.is_empty() {
                        if let Ok(json) = serde_json::to_string_pretty(&final_manifest) {
                            let _ = crate::config::atomic_write_file(&manifest_path, &json);
                        }
                    } else if manifest_path.is_file() {
                        let _ = fs::remove_file(&manifest_path);
                    }
                    return Err(err);
                }

                final_manifest.overwritten.extend(pending_overwritten);
                final_manifest.added.extend(pending_added);

                // Phase 4: Copy ONLY delta winners in one bounded 4-worker parallel pass
                let deploy_res = if to_copy.is_empty() {
                    Ok(())
                } else {
                    let mut dirs: Vec<&Path> =
                        to_copy.iter().filter_map(|f| f.dst.parent()).collect();
                    dirs.sort();
                    dirs.dedup();
                    for dir in dirs {
                        let _ = fs::create_dir_all(dir);
                    }
                    Self::run_file_copies_bounded(&to_copy, |f| {
                        Self::copy_file_overwrite_if_changed(&f.src, &f.dst)
                    })
                };

                if deploy_res.is_ok() {
                    final_manifest.mod_fingerprint = Some(current_fp);
                    final_manifest.deployed_sizes = expected_sizes_lower;
                    final_manifest.deployed_sources = new_deployed_sources;
                    if final_manifest.overwritten.is_empty() && vanilla_backup_dir.exists() {
                        let _ = fs::remove_dir_all(&vanilla_backup_dir);
                    }
                } else {
                    if !final_manifest.overwritten.is_empty() || !final_manifest.added.is_empty() {
                        if let Ok(json) = serde_json::to_string_pretty(&final_manifest) {
                            let _ = crate::config::atomic_write_file(&manifest_path, &json);
                        }
                    }
                    return deploy_res;
                }
            }
        }

        // Unified theme_fingerprint fast-skip for font, sound, and cursor themes
        let current_theme_fp = Self::compute_theme_fingerprint(version_dir, config, is_studio_dir);
        let skip_themes = !any_theme_file_touched_by_mods
            && final_manifest.theme_fingerprint.as_deref() == Some(current_theme_fp.as_str());

        let mut manifest_dirty = mods_changed;

        if !skip_themes {
            // 4-6. Apply or restore font, sound, and cursor themes; propagate write failures
            // and stamp post_theme_fp ONLY when all three succeed.
            let theme_res = Self::apply_font_theme(version_dir, config)
                .and_then(|_| Self::apply_sound_theme(version_dir, config))
                .and_then(|_| Self::apply_cursor_theme(version_dir, config));
            match theme_res {
                Ok(()) => {
                    let post_theme_fp =
                        Self::compute_theme_fingerprint(version_dir, config, is_studio_dir);
                    if final_manifest.theme_fingerprint.as_deref() != Some(post_theme_fp.as_str()) {
                        final_manifest.theme_fingerprint = Some(post_theme_fp);
                        manifest_dirty = true;
                    }
                }
                Err(err) => {
                    final_manifest.theme_fingerprint = None;
                    if !final_manifest.overwritten.is_empty() || !final_manifest.added.is_empty() {
                        if let Ok(json) = serde_json::to_string_pretty(&final_manifest) {
                            let _ = crate::config::atomic_write_file(&manifest_path, &json);
                        }
                    }
                    return Err(err);
                }
            }
        }

        let has_tracked_mod_files =
            !final_manifest.overwritten.is_empty() || !final_manifest.added.is_empty();
        let has_active_theme = Self::has_active_theme_for_dir(config, is_studio_dir);

        if has_tracked_mod_files || has_active_theme {
            if manifest_dirty || !manifest_path.is_file() {
                if let Ok(json) = serde_json::to_string_pretty(&final_manifest) {
                    let _ = crate::config::atomic_write_file(&manifest_path, &json);
                }
            }
        } else if manifest_path.is_file() {
            let _ = fs::remove_file(&manifest_path);
        }

        Ok(())
    }

    fn is_protected_binary_path(path: &Path) -> bool {
        crate::backup::BackupManager::is_blocked_binary_ext(path)
    }

    fn sanitize_rel_content_path(rel: &str) -> Option<PathBuf> {
        let trimmed = rel.trim();
        if trimmed.is_empty() || trimmed.contains('\0') || trimmed.contains(':') {
            return None;
        }
        let mut out = PathBuf::new();
        for comp in Path::new(trimmed).components() {
            match comp {
                std::path::Component::Normal(seg) => {
                    if seg.to_string_lossy().starts_with('.') {
                        return None;
                    }
                    out.push(seg);
                }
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
                    let mut remaining_added: Vec<String> = Vec::new();
                    for rel in &manifest.added {
                        if let Some(rel_path) = Self::sanitize_rel_content_path(rel) {
                            let dest_file = target_content.join(&rel_path);
                            if dest_file.is_file() && !Self::is_protected_binary_path(&dest_file) {
                                let _ = Self::clear_readonly_if_set(&dest_file);
                                match fs::remove_file(&dest_file) {
                                    Ok(()) => {
                                        Self::prune_empty_parent_dirs(
                                            dest_file.parent(),
                                            &target_content,
                                        );
                                    }
                                    Err(e) => {
                                        remaining_added.push(rel.clone());
                                        if restore_err.is_none() {
                                            restore_err = Some(e);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if !remaining_added.is_empty() && restore_err.is_some() {
                        // Persist any unremoved added entries if other files were already restored
                        let mut updated = manifest.clone();
                        updated.added = remaining_added;
                        if let Ok(json) = serde_json::to_string_pretty(&updated) {
                            let _ = crate::config::atomic_write_file(&manifest_path, &json);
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
        let target_content = version_dir.join("content");
        let manifest_path = version_dir.join(".oxidestrap_mod_manifest.json");
        let vanilla_backup_dir = version_dir.join(".oxidestrap_vanilla_backup");

        // 1. Restore tracked manifest files BEFORE restoring font/sound/cursor themes so
        // two-layer backups always unwind cleanly to true vanilla.
        let manifest_existed = manifest_path.is_file();
        Self::restore_tracked_manifest_files(version_dir)?;
        let manifest_cleanly_restored = manifest_existed;
        if vanilla_backup_dir.exists() {
            let _ = fs::remove_dir_all(&vanilla_backup_dir);
        }

        // 2. Restore vanilla fonts, death sounds, and cursors
        let vanilla_cfg = AppConfig::default();
        let _ = Self::apply_font_theme(version_dir, &vanilla_cfg);
        let _ = Self::apply_sound_theme(version_dir, &vanilla_cfg);
        let _ = Self::apply_cursor_theme(version_dir, &vanilla_cfg);

        // 3. Pre-manifest fallback sweep: SKIP whenever .oxidestrap_mod_manifest.json existed and
        // restored cleanly (prevents destroying vanilla files that happen to match disabled/enabled packs).
        if !manifest_cleanly_restored && target_content.is_dir() {
            let disabled_packs: HashSet<String> = AppConfig::load()
                .disabled_mod_packs
                .into_iter()
                .map(|s| s.to_ascii_lowercase())
                .collect();
            let mut mod_sources: Vec<(PathBuf, PathBuf)> = Vec::new();
            let packs_dir = Paths::mod_packs_dir();
            if packs_dir.is_dir() && !crate::backup::BackupManager::is_symlink_or_reparse_point(&packs_dir) {
                if let Ok(entries) = fs::read_dir(&packs_dir) {
                    for entry in entries.flatten() {
                        let pack_path = entry.path();
                        let pack_name = entry.file_name().to_string_lossy().to_string();
                        if pack_name.starts_with('.')
                            || disabled_packs.contains(&pack_name.to_ascii_lowercase())
                            || crate::backup::BackupManager::is_symlink_or_reparse_point(&pack_path)
                            || !pack_path.is_dir()
                        {
                            continue;
                        }
                        let content_sub = pack_path.join("content");
                        if content_sub.is_dir()
                            && !crate::backup::BackupManager::is_symlink_or_reparse_point(&content_sub)
                        {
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
                                    if crate::backup::BackupManager::is_symlink_or_reparse_point(&p) {
                                        continue;
                                    }
                                    let Ok(meta) = fs::symlink_metadata(&p) else {
                                        continue;
                                    };
                                    if meta.is_dir() {
                                        Self::collect_sweep_sources(&pack_path, &p, &mut mod_sources);
                                    } else if meta.is_file()
                                        && !Self::is_corrupt_placeholder_with_meta(&p, &meta)
                                    {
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
            if loose_content.is_dir()
                && !crate::backup::BackupManager::is_symlink_or_reparse_point(&loose_content)
            {
                Self::collect_sweep_sources(&loose_content, &loose_content, &mut mod_sources);
            }

            for (rel_path, src_path) in mod_sources {
                if Self::is_protected_binary_path(&rel_path)
                    || Self::has_dot_prefixed_segment(&rel_path)
                {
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
        Self::collect_sweep_sources_bounded(base, dir, 0, out);
    }

    fn collect_sweep_sources_bounded(
        base: &Path,
        dir: &Path,
        depth: usize,
        out: &mut Vec<(PathBuf, PathBuf)>,
    ) {
        if depth >= MAX_MOD_WALK_DEPTH
            || crate::backup::BackupManager::is_symlink_or_reparse_point(dir)
        {
            return;
        }
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                if entry.file_name().to_string_lossy().starts_with('.') {
                    continue;
                }
                let p = entry.path();
                if crate::backup::BackupManager::is_symlink_or_reparse_point(&p) {
                    continue;
                }
                let Ok(meta) = fs::symlink_metadata(&p) else {
                    continue;
                };
                if meta.is_dir() {
                    Self::collect_sweep_sources_bounded(base, &p, depth + 1, out);
                } else if meta.is_file() && !Self::is_corrupt_placeholder_with_meta(&p, &meta) {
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
        Self::collect_files_bounded(src, dst, 0, files, config)
    }

    fn collect_files_bounded(
        src: &Path,
        dst: &Path,
        depth: usize,
        files: &mut Vec<(std::path::PathBuf, std::path::PathBuf)>,
        config: &AppConfig,
    ) -> std::io::Result<()> {
        if depth >= MAX_MOD_WALK_DEPTH
            || crate::backup::BackupManager::is_symlink_or_reparse_point(src)
        {
            return Ok(());
        }
        let Ok(meta) = fs::symlink_metadata(src) else {
            return Ok(());
        };
        if !meta.is_dir() {
            if meta.is_file()
                && !Self::is_corrupt_placeholder_with_meta(src, &meta)
                && !Self::is_protected_binary_path(dst)
            {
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
            let fname_os = entry.file_name();
            if fname_os.to_string_lossy().starts_with('.') {
                continue;
            }
            let path = entry.path();
            if crate::backup::BackupManager::is_symlink_or_reparse_point(&path) {
                continue;
            }
            let Ok(entry_meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            let dest_path = dst.join(&fname_os);

            if entry_meta.is_dir() {
                Self::collect_files_bounded(&path, &dest_path, depth + 1, files, config)?;
            } else if entry_meta.is_file()
                && !Self::is_corrupt_placeholder_with_meta(&path, &entry_meta)
                && !Self::is_protected_binary_path(&dest_path)
            {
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

        // Animated .ani custom cursor auto-blanks Player ONLY (never Studio when monitor_hz_cursor_overlay=false),
        // including ClickDetector/DragDetector hover sprites so nothing conflicts on top of the live overlay.
        let p_drag_dir = player_ver.join("content").join("textures").join("Cursors").join("DragDetector");
        fs::create_dir_all(&p_drag_dir).unwrap();
        let hover_orig = b"VANILLA_HOVER_CURSOR".to_vec();
        fs::write(p_drag_dir.join("HoverCursor.png"), &hover_orig).unwrap();

        let win_ani = std::path::Path::new(r"C:\Windows\Cursors\aero_busy.ani");
        if win_ani.is_file() {
            cfg.cursor_theme = CursorTheme::Custom;
            cfg.custom_cursor_path = Some(win_ani.to_string_lossy().to_string());
            cfg.monitor_hz_cursor_overlay = false;
            cfg.apply_mods_to_studio = false;
            assert!(AssetModManager::is_animated_custom_cursor(&cfg));
            assert!(AssetModManager::should_use_cursor_overlay(&cfg, false));
            assert!(
                !AssetModManager::should_use_cursor_overlay(&cfg, true),
                "Studio must never enable cursor overlay when monitor_hz_cursor_overlay is false"
            );

            AssetModManager::apply_cursor_theme(&player_ver, &cfg).unwrap();
            AssetModManager::sync_studio_cursor_overlay(&studio_ver, &cfg).unwrap();
            let (pw, ph, prgba) =
                AssetModManager::decode_png_rgba(&fs::read(p_cursors.join("ArrowCursor.png")).unwrap())
                    .unwrap();
            assert_eq!((pw, ph, prgba), (1, 1, vec![0, 0, 0, 0]));
            assert_eq!(
                fs::read(s_cursors.join("ArrowCursor.png")).unwrap(),
                vanilla_bytes,
                "Studio must remain on vanilla cursors when monitor_hz_cursor_overlay and apply_mods_to_studio are false"
            );

            // ClickDetector DragCursor.png (created transparent) & DragDetector HoverCursor.png (blanked)
            let p_drag_cursor = player_ver.join("content").join("textures").join("DragCursor.png");
            let (dw, dh, drgba) =
                AssetModManager::decode_png_rgba(&fs::read(&p_drag_cursor).unwrap()).unwrap();
            assert_eq!((dw, dh, drgba), (1, 1, vec![0, 0, 0, 0]));
            let (hw, hh, hrgba) =
                AssetModManager::decode_png_rgba(&fs::read(p_drag_dir.join("HoverCursor.png")).unwrap())
                    .unwrap();
            assert_eq!((hw, hh, hrgba), (1, 1, vec![0, 0, 0, 0]));

            // Switching back to Default restores Player vanilla backups & removes created DragCursor.png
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
    fn test_studio_overlay_never_triggers_on_animated_player_cursor_when_disabled() {
        let base = std::env::temp_dir().join(format!(
            "test_studio_no_overlay_animated_player_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let studio_ver = base.join("studio_ver");
        let s_cursors = studio_ver
            .join("content")
            .join("textures")
            .join("Cursors")
            .join("KeyboardMouse");
        fs::create_dir_all(&s_cursors).unwrap();
        fs::write(studio_ver.join("RobloxStudioBeta.exe"), b"STUDIO_STUB").unwrap();

        let vanilla_arrow = crate::assets::CURSOR_2006_ARROW_PNG.to_vec();
        let vanilla_far = crate::assets::CURSOR_2006_ARROW_FAR_PNG.to_vec();
        fs::write(s_cursors.join("ArrowCursor.png"), &vanilla_arrow).unwrap();
        fs::write(s_cursors.join("ArrowFarCursor.png"), &vanilla_far).unwrap();

        // Build a deterministic 2-frame animated GIF on disk so this regression runs everywhere
        let gif_path = base.join("player_animated.gif");
        {
            use image::codecs::gif::GifEncoder;
            use image::{Delay, Frame, RgbaImage};
            let mut gif_bytes = Vec::new();
            {
                let mut enc = GifEncoder::new(&mut gif_bytes);
                let f1 = RgbaImage::from_pixel(8, 8, image::Rgba([255, 0, 0, 255]));
                let f2 = RgbaImage::from_pixel(8, 8, image::Rgba([0, 255, 0, 255]));
                enc.encode_frame(Frame::from_parts(f1, 0, 0, Delay::from_numer_denom_ms(60, 1)))
                    .unwrap();
                enc.encode_frame(Frame::from_parts(f2, 0, 0, Delay::from_numer_denom_ms(60, 1)))
                    .unwrap();
            }
            fs::write(&gif_path, gif_bytes).unwrap();
        }

        // First blank Studio via monitor_hz_cursor_overlay = true so we verify restore on disable
        let mut cfg = AppConfig::default();
        cfg.cursor_theme = CursorTheme::Custom;
        cfg.custom_cursor_path = Some(gif_path.to_string_lossy().to_string());
        cfg.monitor_hz_cursor_overlay = true;
        cfg.apply_mods_to_studio = false;
        assert!(AssetModManager::is_animated_custom_cursor(&cfg));
        assert!(AssetModManager::should_use_cursor_overlay(&cfg, true));
        AssetModManager::sync_studio_cursor_overlay(&studio_ver, &cfg).unwrap();
        let (bw, bh, brgba) =
            AssetModManager::decode_png_rgba(&fs::read(s_cursors.join("ArrowCursor.png")).unwrap())
                .unwrap();
        assert_eq!((bw, bh, brgba), (1, 1, vec![0, 0, 0, 0]));

        // Turn off Studio Monitor-Hz overlay while keeping animated Player GIF active:
        // Studio overlay MUST NOT start and sync_studio_cursor_overlay MUST restore vanilla Studio cursors!
        cfg.monitor_hz_cursor_overlay = false;
        cfg.apply_mods_to_studio = false;
        assert!(AssetModManager::is_animated_custom_cursor(&cfg));
        assert!(AssetModManager::should_use_cursor_overlay(&cfg, false));
        assert!(!AssetModManager::should_use_cursor_overlay(&cfg, true));

        AssetModManager::sync_studio_cursor_overlay(&studio_ver, &cfg).unwrap();
        assert_eq!(fs::read(s_cursors.join("ArrowCursor.png")).unwrap(), vanilla_arrow);
        assert_eq!(fs::read(s_cursors.join("ArrowFarCursor.png")).unwrap(), vanilla_far);

        // Even if apply_mods_to_studio = true, Studio overlay still stays false when monitor_hz_cursor_overlay = false
        cfg.apply_mods_to_studio = true;
        assert!(!AssetModManager::should_use_cursor_overlay(&cfg, true));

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

    #[test]
    fn test_corrupt_placeholder_with_meta_zero_open_guard_and_sound_thresholds() {
        let dir = std::env::temp_dir().join(format!(
            "oxidestrap_placeholder_fastguard_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // 1. Non-sound file <= 256B containing "Placeholder" IS caught
        let small_placeholder = dir.join("tex_small.png");
        fs::write(&small_placeholder, b"Dummy Placeholder file bytes").unwrap();
        let meta = fs::metadata(&small_placeholder).unwrap();
        assert!(AssetModManager::is_corrupt_placeholder_with_meta(&small_placeholder, &meta));
        assert!(AssetModManager::is_corrupt_placeholder(&small_placeholder));

        // 2. Non-sound file <= 256B without "Placeholder" returns false
        let small_valid = dir.join("tex_valid.png");
        fs::write(&small_valid, b"\x89PNG\r\n\x1a\nvalid_small_texture_bytes").unwrap();
        let meta_v = fs::metadata(&small_valid).unwrap();
        assert!(!AssetModManager::is_corrupt_placeholder_with_meta(&small_valid, &meta_v));

        // 3. Non-sound file > 256B skips opening completely (even if bytes start with "Placeholder")
        let big_nonsound = dir.join("tex_big.png");
        let mut big_payload = b"Placeholder ".to_vec();
        big_payload.resize(300, b'X');
        fs::write(&big_nonsound, &big_payload).unwrap();
        let meta_big = fs::metadata(&big_nonsound).unwrap();
        assert!(!AssetModManager::is_corrupt_placeholder_with_meta(&big_nonsound, &meta_big));

        // 4. Sound files < 1000B immediately return true without opening
        let tiny_ouch = dir.join("ouch.ogg");
        fs::write(&tiny_ouch, vec![0x4Fu8; 999]).unwrap();
        let meta_tiny = fs::metadata(&tiny_ouch).unwrap();
        assert!(AssetModManager::is_corrupt_placeholder_with_meta(&tiny_ouch, &meta_tiny));

        let tiny_mp3 = dir.join("ouch.mp3");
        fs::write(&tiny_mp3, vec![0xFFu8; 500]).unwrap();
        let meta_mp3 = fs::metadata(&tiny_mp3).unwrap();
        assert!(AssetModManager::is_corrupt_placeholder_with_meta(&tiny_mp3, &meta_mp3));

        // 5. Sound file 1000..4096B containing "Placeholder" IS caught; valid audio in range is allowed
        let mid_placeholder_sound = dir.join("oof.ogg");
        let mut mid_ph = b"OggS Placeholder dummy".to_vec();
        mid_ph.resize(1500, b'0');
        fs::write(&mid_placeholder_sound, &mid_ph).unwrap();
        let meta_mid_ph = fs::metadata(&mid_placeholder_sound).unwrap();
        assert!(AssetModManager::is_corrupt_placeholder_with_meta(
            &mid_placeholder_sound,
            &meta_mid_ph
        ));

        let mid_valid_sound = dir.join("ouch.ogg");
        fs::write(&mid_valid_sound, vec![0x55u8; 2048]).unwrap();
        let meta_mid_v = fs::metadata(&mid_valid_sound).unwrap();
        assert!(!AssetModManager::is_corrupt_placeholder_with_meta(
            &mid_valid_sound,
            &meta_mid_v
        ));

        // 6. Sound file >= 4096B returns false with zero-open guard
        let big_sound = dir.join("ouch.ogg");
        let mut big_snd = b"Placeholder audio header".to_vec();
        big_snd.resize(4096, b'Z');
        fs::write(&big_sound, &big_snd).unwrap();
        let meta_big_snd = fs::metadata(&big_sound).unwrap();
        assert!(!AssetModManager::is_corrupt_placeholder_with_meta(
            &big_sound,
            &meta_big_snd
        ));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_theme_fingerprint_fast_skips_unchanged_and_self_heals_on_external_tamper() {
        let guard = TestOxideDirGuard::new("theme_fp_fastskip");
        let version_dir = guard.root.join("version_theme");
        let fonts_dir = version_dir.join("content").join("fonts");
        let families_dir = fonts_dir.join("families");
        let sounds_dir = version_dir.join("content").join("sounds");
        let cursors_dir = version_dir
            .join("content")
            .join("textures")
            .join("Cursors")
            .join("KeyboardMouse");
        fs::create_dir_all(&families_dir).unwrap();
        fs::create_dir_all(&sounds_dir).unwrap();
        fs::create_dir_all(&cursors_dir).unwrap();

        let font_target = fonts_dir.join("BuilderSans-Regular.otf");
        let sound_target = sounds_dir.join("ouch.ogg");
        let cursor_target = cursors_dir.join("ArrowCursor.png");
        let cursor_far_target = cursors_dir.join("ArrowFarCursor.png");
        let vanilla_font = b"VANILLA_FONT_BYTES_1234";
        let vanilla_sound = vec![0x77u8; 4096];
        let vanilla_cursor = crate::assets::CURSOR_2006_ARROW_PNG;

        fs::write(&font_target, vanilla_font).unwrap();
        fs::write(families_dir.join("BuilderSans.json"), r#"{"name":"Builder Sans"}"#).unwrap();
        fs::write(&sound_target, &vanilla_sound).unwrap();
        fs::write(&cursor_target, vanilla_cursor).unwrap();
        fs::write(&cursor_far_target, vanilla_cursor).unwrap();

        let custom_font_src = guard.root.join("my_font.ttf");
        fs::write(&custom_font_src, b"CUSTOM_THEME_FONT_DATA_V1").unwrap();
        let custom_cursor_src = guard.root.join("my_static_cursor.png");
        image::RgbaImage::from_pixel(16, 16, image::Rgba([20, 220, 255, 255]))
            .save(&custom_cursor_src)
            .unwrap();

        let mut cfg = AppConfig::default();
        cfg.font_theme = FontTheme::Custom;
        cfg.custom_font_path = Some(custom_font_src.to_string_lossy().into_owned());
        cfg.sound_theme = crate::config::SoundTheme::Minecraft;
        cfg.cursor_theme = CursorTheme::Custom;
        cfg.custom_cursor_path = Some(custom_cursor_src.to_string_lossy().into_owned());

        // 1. Initial apply_mods writes all 3 themes, disk cursor cache, and theme_fingerprint in manifest
        AssetModManager::apply_mods(&version_dir, &cfg).unwrap();
        assert_eq!(fs::read(&font_target).unwrap(), b"CUSTOM_THEME_FONT_DATA_V1");
        assert_eq!(fs::read(&sound_target).unwrap(), AssetModManager::SOUND_MINECRAFT_HURT);
        let baked_cursor_bytes = fs::read(&cursor_target).unwrap();
        assert!(baked_cursor_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_ne!(baked_cursor_bytes, vanilla_cursor);

        // Disk cache under Paths::oxidestrap_dir()/cache/cursors must have cached the baked PNG
        let cache_dir = Paths::oxidestrap_dir().join("cache").join("cursors");
        let cached_pngs: Vec<_> = fs::read_dir(&cache_dir)
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("png"))
            .collect();
        assert_eq!(cached_pngs.len(), 1, "expected 1 cached baked cursor PNG");

        let manifest_path = version_dir.join(".oxidestrap_mod_manifest.json");
        let manifest_1: ModDeployManifest =
            serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
        assert!(manifest_1.theme_fingerprint.is_some());
        assert_eq!(
            manifest_1.theme_fingerprint.as_deref(),
            Some(AssetModManager::compute_theme_fingerprint(&version_dir, &cfg, false).as_str())
        );

        let m_font_1 = fs::metadata(&font_target).unwrap().modified().unwrap();
        let m_sound_1 = fs::metadata(&sound_target).unwrap().modified().unwrap();
        let m_cursor_1 = fs::metadata(&cursor_target).unwrap().modified().unwrap();
        let m_manifest_1 = fs::metadata(&manifest_path).unwrap().modified().unwrap();

        // 2. Unchanged second apply_mods must fast-skip ALL 3 themes in O(stat) without touching files or manifest
        std::thread::sleep(std::time::Duration::from_millis(30));
        AssetModManager::apply_mods(&version_dir, &cfg).unwrap();
        assert_eq!(fs::metadata(&font_target).unwrap().modified().unwrap(), m_font_1);
        assert_eq!(fs::metadata(&sound_target).unwrap().modified().unwrap(), m_sound_1);
        assert_eq!(fs::metadata(&cursor_target).unwrap().modified().unwrap(), m_cursor_1);
        assert_eq!(fs::metadata(&manifest_path).unwrap().modified().unwrap(), m_manifest_1);

        // 3. Self-heal guarantee: deleting/truncating/tampering any target invalidates theme_fingerprint and re-applies
        std::thread::sleep(std::time::Duration::from_millis(30));
        fs::remove_file(&font_target).unwrap();
        fs::write(&sound_target, b"truncated").unwrap();
        fs::write(&cursor_target, b"tampered_cursor").unwrap();
        assert_ne!(
            manifest_1.theme_fingerprint.as_deref(),
            Some(AssetModManager::compute_theme_fingerprint(&version_dir, &cfg, false).as_str())
        );

        AssetModManager::apply_mods(&version_dir, &cfg).unwrap();
        assert_eq!(fs::read(&font_target).unwrap(), b"CUSTOM_THEME_FONT_DATA_V1");
        assert_eq!(fs::read(&sound_target).unwrap(), AssetModManager::SOUND_MINECRAFT_HURT);
        assert_eq!(fs::read(&cursor_target).unwrap(), baked_cursor_bytes);

        // 4. Safe Mode bypasses fast-skip, restores vanilla, and removes manifest & backups
        AssetModManager::strip_mods_for_safe_mode(&version_dir).unwrap();
        assert_eq!(fs::read(&font_target).unwrap(), vanilla_font);
        assert_eq!(fs::read(&sound_target).unwrap(), vanilla_sound);
        assert_eq!(fs::read(&cursor_target).unwrap(), vanilla_cursor);
        assert!(!manifest_path.exists());
        assert!(!cursors_dir.join(".backup_cursors").exists());

        // 5. Next normal apply_mods re-applies cleanly after Safe Mode, then Default removes manifest
        AssetModManager::apply_mods(&version_dir, &cfg).unwrap();
        assert_eq!(fs::read(&font_target).unwrap(), b"CUSTOM_THEME_FONT_DATA_V1");
        assert!(manifest_path.is_file());

        cfg.font_theme = FontTheme::Default;
        cfg.sound_theme = crate::config::SoundTheme::Default;
        cfg.cursor_theme = CursorTheme::Default;
        AssetModManager::apply_mods(&version_dir, &cfg).unwrap();
        assert_eq!(fs::read(&font_target).unwrap(), vanilla_font);
        assert_eq!(fs::read(&sound_target).unwrap(), vanilla_sound);
        assert_eq!(fs::read(&cursor_target).unwrap(), vanilla_cursor);
        assert!(!manifest_path.exists());
    }

    #[test]
    fn test_cursor_restore_cleans_backup_dir_and_default_sound_preserves_vanilla_audio() {
        let base = std::env::temp_dir().join(format!(
            "oxidestrap_cursor_cleanup_default_sound_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let ver = base.join("ver");
        let sounds_dir = ver.join("content").join("sounds");
        let cursors_dir = ver
            .join("content")
            .join("textures")
            .join("Cursors")
            .join("KeyboardMouse");
        fs::create_dir_all(&sounds_dir).unwrap();
        fs::create_dir_all(&cursors_dir).unwrap();

        // 1. Valid vanilla ouch.ogg (distinct from embedded SOUND_DEFAULT_PUFF) must NOT be overwritten
        // when SoundTheme::Default and no .vanilla_backup exists!
        let ouch_path = sounds_dir.join("ouch.ogg");
        let custom_vanilla_audio = vec![0x42u8; 4096];
        fs::write(&ouch_path, &custom_vanilla_audio).unwrap();
        let m_ouch_1 = fs::metadata(&ouch_path).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));

        let mut cfg = AppConfig::default();
        cfg.sound_theme = crate::config::SoundTheme::Default;
        AssetModManager::apply_sound_theme(&ver, &cfg).unwrap();
        assert_eq!(fs::read(&ouch_path).unwrap(), custom_vanilla_audio);
        assert_eq!(fs::metadata(&ouch_path).unwrap().modified().unwrap(), m_ouch_1);
        assert!(!sounds_dir.join(".vanilla_backup").exists());

        // 2. Cursor apply creates .backup_cursors; restoring to Default restores vanilla & deletes .backup_cursors/
        let arrow = cursors_dir.join("ArrowCursor.png");
        let arrow_far = cursors_dir.join("ArrowFarCursor.png");
        let vanilla_arrow = b"\x89PNG\r\n\x1a\nVANILLA_ARROW_PAYLOAD".to_vec();
        let vanilla_far = b"\x89PNG\r\n\x1a\nVANILLA_FAR_PAYLOAD".to_vec();
        fs::write(&arrow, &vanilla_arrow).unwrap();
        fs::write(&arrow_far, &vanilla_far).unwrap();

        // Crosshair PNG cache returns deterministic valid PNG across calls
        let cross_1 = AssetModManager::generate_builtin_cursor_png(&CursorTheme::Crosshair).unwrap();
        let cross_2 = AssetModManager::generate_builtin_cursor_png(&CursorTheme::Crosshair).unwrap();
        assert_eq!(cross_1, cross_2);
        assert!(cross_1.starts_with(b"\x89PNG\r\n\x1a\n"));

        cfg.cursor_theme = CursorTheme::Crosshair;
        AssetModManager::apply_cursor_theme(&ver, &cfg).unwrap();
        let backup_dir = cursors_dir.join(".backup_cursors");
        assert!(backup_dir.is_dir());
        assert_eq!(fs::read(&arrow).unwrap(), cross_1);

        cfg.cursor_theme = CursorTheme::Default;
        AssetModManager::apply_cursor_theme(&ver, &cfg).unwrap();
        assert_eq!(fs::read(&arrow).unwrap(), vanilla_arrow);
        assert_eq!(fs::read(&arrow_far).unwrap(), vanilla_far);
        assert!(
            !backup_dir.exists(),
            ".backup_cursors/ must be removed once all roles are restored to vanilla"
        );

        // Subsequent Default call takes 1-stat fast-exit with zero disk writes
        let m_arrow_restored = fs::metadata(&arrow).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        AssetModManager::apply_cursor_theme(&ver, &cfg).unwrap();
        assert_eq!(fs::metadata(&arrow).unwrap().modified().unwrap(), m_arrow_restored);
        assert!(!backup_dir.exists());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_winner_first_incremental_delta_deploy_and_parallel_pack_scan() {
        let guard = TestOxideDirGuard::new("winner_first_delta");
        let packs_dir = Paths::mod_packs_dir();

        // 3 enabled packs exercises parallel pack scan (std::thread::scope) + priority resolution
        let p1_tex = packs_dir.join("Pack1").join("content").join("textures");
        let p2_tex = packs_dir.join("Pack2").join("content").join("textures");
        let p3_tex = packs_dir.join("Pack3").join("content").join("textures");
        fs::create_dir_all(&p1_tex).unwrap();
        fs::create_dir_all(&p2_tex).unwrap();
        fs::create_dir_all(&p3_tex).unwrap();

        // Same-length conflicting shared.png across all 3 packs (tests source identity tracking on reorder!)
        fs::write(p1_tex.join("shared.png"), b"PACK1_SHARED").unwrap();
        fs::write(p2_tex.join("shared.png"), b"PACK2_SHARED").unwrap();
        fs::write(p3_tex.join("shared.png"), b"PACK3_SHARED").unwrap();
        fs::write(p1_tex.join("p1_only.png"), b"P1_ONLY_DATA").unwrap();
        fs::write(p2_tex.join("p2_only.png"), b"P2_ONLY_V1").unwrap();
        fs::write(p3_tex.join("p3_only.png"), b"P3_ONLY_DATA").unwrap();
        fs::write(p2_tex.join("untouched.png"), b"UNTOUCHED_DATA").unwrap();

        let version_dir = guard.root.join("version_delta");
        let ver_tex = version_dir.join("content").join("textures");
        fs::create_dir_all(&ver_tex).unwrap();
        fs::write(ver_tex.join("shared.png"), b"VANILLA_SHRD").unwrap();
        fs::write(ver_tex.join("p1_only.png"), b"VANILLA_P1_ORIG").unwrap();

        let mut cfg = AppConfig::default();
        cfg.mod_pack_order = vec!["Pack1".into(), "Pack2".into(), "Pack3".into()];

        // 1. Initial winner-first deploy
        AssetModManager::apply_mods(&version_dir, &cfg).unwrap();
        assert_eq!(fs::read(ver_tex.join("shared.png")).unwrap(), b"PACK1_SHARED");
        assert_eq!(fs::read(ver_tex.join("p1_only.png")).unwrap(), b"P1_ONLY_DATA");
        assert_eq!(fs::read(ver_tex.join("p2_only.png")).unwrap(), b"P2_ONLY_V1");
        assert_eq!(fs::read(ver_tex.join("p3_only.png")).unwrap(), b"P3_ONLY_DATA");
        assert_eq!(fs::read(ver_tex.join("untouched.png")).unwrap(), b"UNTOUCHED_DATA");

        let backup_shared = version_dir
            .join(".oxidestrap_vanilla_backup")
            .join("textures")
            .join("shared.png");
        let backup_p1 = version_dir
            .join(".oxidestrap_vanilla_backup")
            .join("textures")
            .join("p1_only.png");
        assert_eq!(fs::read(&backup_shared).unwrap(), b"VANILLA_SHRD");
        assert_eq!(fs::read(&backup_p1).unwrap(), b"VANILLA_P1_ORIG");

        let m_shared_1 = fs::metadata(ver_tex.join("shared.png")).unwrap().modified().unwrap();
        let m_p1_1 = fs::metadata(ver_tex.join("p1_only.png")).unwrap().modified().unwrap();
        let m_untouched_1 = fs::metadata(ver_tex.join("untouched.png")).unwrap().modified().unwrap();
        let m_backup_shared_1 = fs::metadata(&backup_shared).unwrap().modified().unwrap();

        // 2. Edit 1 file (p2_only.png) -> delta deploy updates ONLY p2_only.png; untouched files & backups keep exact mtime!
        std::thread::sleep(std::time::Duration::from_millis(30));
        fs::write(p2_tex.join("p2_only.png"), b"P2_ONLY_V2_EDITED").unwrap();
        AssetModManager::apply_mods(&version_dir, &cfg).unwrap();
        assert_eq!(fs::read(ver_tex.join("p2_only.png")).unwrap(), b"P2_ONLY_V2_EDITED");
        assert_eq!(fs::metadata(ver_tex.join("shared.png")).unwrap().modified().unwrap(), m_shared_1);
        assert_eq!(fs::metadata(ver_tex.join("p1_only.png")).unwrap().modified().unwrap(), m_p1_1);
        assert_eq!(fs::metadata(ver_tex.join("untouched.png")).unwrap().modified().unwrap(), m_untouched_1);
        assert_eq!(fs::metadata(&backup_shared).unwrap().modified().unwrap(), m_backup_shared_1);

        // 3. Reorder Pack2 above Pack1 (same-length shared.png!) -> flips winner to Pack2 while leaving untouched.png untouched
        std::thread::sleep(std::time::Duration::from_millis(30));
        cfg.mod_pack_order = vec!["Pack2".into(), "Pack1".into(), "Pack3".into()];
        AssetModManager::apply_mods(&version_dir, &cfg).unwrap();
        assert_eq!(fs::read(ver_tex.join("shared.png")).unwrap(), b"PACK2_SHARED");
        assert_eq!(fs::metadata(ver_tex.join("untouched.png")).unwrap().modified().unwrap(), m_untouched_1);
        assert_eq!(fs::metadata(&backup_shared).unwrap().modified().unwrap(), m_backup_shared_1);

        // 4. Remove p3_only.png (mod-only) and disable Pack1 (restores p1_only.png from vanilla backup!)
        let m_p2_before_remove = fs::metadata(ver_tex.join("p2_only.png")).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        fs::remove_file(p3_tex.join("p3_only.png")).unwrap();
        cfg.disabled_mod_packs = vec!["Pack1".into()];
        AssetModManager::apply_mods(&version_dir, &cfg).unwrap();

        assert!(!ver_tex.join("p3_only.png").exists(), "removed mod-only file must be deleted");
        assert_eq!(
            fs::read(ver_tex.join("p1_only.png")).unwrap(),
            b"VANILLA_P1_ORIG",
            "removed overwritten file must be restored from vanilla backup"
        );
        assert!(!backup_p1.exists(), "restored file's backup entry must be cleaned up");
        assert!(backup_shared.is_file(), "still-active overwritten file backup must remain");
        assert_eq!(fs::read(ver_tex.join("shared.png")).unwrap(), b"PACK2_SHARED");
        assert_eq!(
            fs::metadata(ver_tex.join("p2_only.png")).unwrap().modified().unwrap(),
            m_p2_before_remove
        );
        assert_eq!(
            fs::metadata(ver_tex.join("untouched.png")).unwrap().modified().unwrap(),
            m_untouched_1
        );
    }

    #[test]
    fn test_two_layer_theme_and_modpack_backup_preserves_true_vanilla() {
        let guard = TestOxideDirGuard::new("two_layer_backup");
        let version_dir = guard.root.join("version_two_layer");
        let fonts_dir = version_dir.join("content").join("fonts");
        fs::create_dir_all(&fonts_dir).unwrap();
        let target_font = fonts_dir.join("BuilderSans-Regular.otf");
        let true_vanilla = b"TRUE_VANILLA_BUILDERSANS_BYTES";
        fs::write(&target_font, true_vanilla).unwrap();

        // Step 1: Apply custom font theme FIRST (creates content/fonts/.vanilla_backup)
        let custom_theme_font = guard.root.join("theme_font.otf");
        fs::write(&custom_theme_font, b"THEME_FONT_BYTES_12345").unwrap();
        let mut cfg = AppConfig::default();
        cfg.font_theme = FontTheme::Custom;
        cfg.custom_font_path = Some(custom_theme_font.to_string_lossy().into_owned());
        AssetModManager::apply_mods(&version_dir, &cfg).unwrap();
        assert_eq!(fs::read(&target_font).unwrap(), b"THEME_FONT_BYTES_12345");

        // Step 2: Now add a modpack that ALSO overwrites BuilderSans-Regular.otf
        let pack_fonts = Paths::mod_packs_dir()
            .join("FontPack")
            .join("content")
            .join("fonts");
        fs::create_dir_all(&pack_fonts).unwrap();
        fs::write(pack_fonts.join("BuilderSans-Regular.otf"), b"MODPACK_FONT_BYTES").unwrap();
        AssetModManager::apply_mods(&version_dir, &cfg).unwrap();

        // .oxidestrap_vanilla_backup MUST contain TRUE_VANILLA_BUILDERSANS_BYTES, NOT THEME_FONT_BYTES!
        let manifest_bak = version_dir
            .join(".oxidestrap_vanilla_backup")
            .join("fonts")
            .join("BuilderSans-Regular.otf");
        assert_eq!(
            fs::read(&manifest_bak).unwrap(),
            true_vanilla,
            "modpack vanilla backup must copy from theme backup instead of themed content/"
        );

        // Step 3: Safe Mode restores manifest first, then themes -> true vanilla preserved!
        AssetModManager::strip_mods_for_safe_mode(&version_dir).unwrap();
        assert_eq!(fs::read(&target_font).unwrap(), true_vanilla);
    }

    #[test]
    fn test_safe_mode_skips_fallback_sweep_when_manifest_restores_cleanly() {
        let guard = TestOxideDirGuard::new("safe_mode_skip_sweep");
        let packs_dir = Paths::mod_packs_dir();

        // PackA is enabled (deploys active.png); PackB is disabled (contains vanilla_match.png matching vanilla bytes!)
        let pack_a_tex = packs_dir.join("PackA").join("content").join("textures");
        let pack_b_tex = packs_dir.join("PackB").join("content").join("textures");
        fs::create_dir_all(&pack_a_tex).unwrap();
        fs::create_dir_all(&pack_b_tex).unwrap();
        fs::write(pack_a_tex.join("active.png"), b"ACTIVE_MOD_DATA").unwrap();
        fs::write(pack_b_tex.join("vanilla_match.png"), b"EXACT_VANILLA_BYTES").unwrap();

        let version_dir = guard.root.join("version_sweep");
        let ver_tex = version_dir.join("content").join("textures");
        fs::create_dir_all(&ver_tex).unwrap();
        let vanilla_file = ver_tex.join("vanilla_match.png");
        fs::write(&vanilla_file, b"EXACT_VANILLA_BYTES").unwrap();

        let mut cfg = AppConfig::default();
        cfg.disabled_mod_packs = vec!["PackB".into()];
        AssetModManager::apply_mods(&version_dir, &cfg).unwrap();
        assert!(ver_tex.join("active.png").is_file());
        assert!(version_dir.join(".oxidestrap_mod_manifest.json").is_file());

        // Safe Mode restores cleanly via manifest and SKIPS fallback sweep -> vanilla_match.png survives!
        AssetModManager::strip_mods_for_safe_mode(&version_dir).unwrap();
        assert!(!ver_tex.join("active.png").exists());
        assert_eq!(
            fs::read(&vanilla_file).unwrap(),
            b"EXACT_VANILLA_BYTES",
            "Safe Mode must not destroy vanilla files matching a disabled pack"
        );
    }

    #[test]
    fn test_apply_mods_isolates_studio_when_disabled_and_rejects_dot_segment_zip() {
        let guard = TestOxideDirGuard::new("studio_isolation_and_dot_zip");
        let studio_dir = guard.root.join("studio_version");
        let studio_tex = studio_dir.join("content").join("textures");
        fs::create_dir_all(&studio_tex).unwrap();
        fs::write(studio_dir.join("RobloxStudioBeta.exe"), b"MZ_STUB").unwrap();
        fs::write(studio_tex.join("sky.png"), b"STUDIO_VANILLA_SKY").unwrap();

        let pack_tex = Paths::mod_packs_dir()
            .join("PlayerSky")
            .join("content")
            .join("textures");
        fs::create_dir_all(&pack_tex).unwrap();
        fs::write(pack_tex.join("sky.png"), b"PLAYER_MOD_SKY").unwrap();

        // 1. With apply_mods_to_studio = false, apply_mods must NOT deploy Player mods to Studio
        let mut cfg = AppConfig::default();
        cfg.apply_mods_to_studio = false;
        AssetModManager::apply_mods(&studio_dir, &cfg).unwrap();
        assert_eq!(fs::read(studio_tex.join("sky.png")).unwrap(), b"STUDIO_VANILLA_SKY");

        // 2. Enabling apply_mods_to_studio deploys to Studio, then disabling strips it back to vanilla
        cfg.apply_mods_to_studio = true;
        AssetModManager::apply_mods(&studio_dir, &cfg).unwrap();
        assert_eq!(fs::read(studio_tex.join("sky.png")).unwrap(), b"PLAYER_MOD_SKY");

        cfg.apply_mods_to_studio = false;
        AssetModManager::apply_mods(&studio_dir, &cfg).unwrap();
        assert_eq!(fs::read(studio_tex.join("sky.png")).unwrap(), b"STUDIO_VANILLA_SKY");

        // 3. Zip containing dot-prefixed segment `.backup_cursors` must be rejected
        let bad_zip = guard.root.join("dot_poison.zip");
        {
            let file = fs::File::create(&bad_zip).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let opts: zip::write::SimpleFileOptions =
                zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            writer
                .start_file("content/textures/Cursors/KeyboardMouse/.backup_cursors/ArrowCursor.png", opts)
                .unwrap();
            writer.write_all(b"POISON_BACKUP").unwrap();
            writer.finish().unwrap();
        }
        let err = AssetModManager::import_mod_pack_from_zip_in(&Paths::mod_packs_dir(), &bad_zip)
            .unwrap_err();
        assert!(
            err.contains("dot-prefixed") || err.contains("Hidden"),
            "expected dot-segment rejection error, got: {}",
            err
        );
    }
}

