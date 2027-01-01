use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Seek, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::config::{atomic_write_file_strict, AppConfig, AppState, ConfigFileLock, Paths, ServerHistoryEntry};

const MAX_BACKUP_ENTRIES: usize = 10_000;
const MAX_BACKUP_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
const MAX_BACKUP_ENTRY_BYTES: u64 = 256 * 1024 * 1024;
const BACKUP_STREAM_BUF_SIZE: usize = 64 * 1024;
const MAX_BACKUP_RECURSION_DEPTH: usize = 32;

static BACKUP_TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupPaths {
    pub oxidestrap_dir: PathBuf,
    pub config_file: PathBuf,
    pub config_backup_file: PathBuf,
    pub state_file: PathBuf,
    pub studio_flags_file: PathBuf,
    pub profiles_dir: PathBuf,
    pub mods_dir: PathBuf,
    pub themes_dir: PathBuf,
    pub cursors_dir: PathBuf,
}

impl BackupPaths {
    pub fn from_live_paths() -> Self {
        Self {
            oxidestrap_dir: Paths::oxidestrap_dir(),
            config_file: Paths::config_file(),
            config_backup_file: Paths::config_backup_file(),
            state_file: Paths::state_file(),
            studio_flags_file: Paths::studio_flags_file(),
            profiles_dir: Paths::profiles_dir(),
            mods_dir: Paths::mods_dir(),
            themes_dir: Paths::themes_dir(),
            cursors_dir: Paths::cursors_dir(),
        }
    }

    #[allow(dead_code)]
    pub fn for_sandbox_dir(root: &Path) -> Self {
        Self {
            oxidestrap_dir: root.to_path_buf(),
            config_file: root.join("config.json"),
            config_backup_file: root.join("config.json.bak"),
            state_file: root.join("state.json"),
            studio_flags_file: root.join("studio_flags.json"),
            profiles_dir: root.join("profiles"),
            mods_dir: root.join("mods"),
            themes_dir: root.join("themes"),
            cursors_dir: root.join("cursors"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct PortableCustomAssets {
    pub font: Option<String>,
    pub sound: Option<String>,
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct BackupManifest {
    pub schema_version: u32,
    pub created_at_unix: u64,
    pub oxidestrap_version: String,
    pub favorite_servers: HashSet<String>,
    pub server_notes: HashMap<String, String>,
    pub server_history: Vec<ServerHistoryEntry>,
    pub custom_assets: PortableCustomAssets,
    pub remapped_paths: HashMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BackupSummary {
    pub profiles_count: usize,
    pub mod_files_count: usize,
    pub custom_assets_count: usize,
    pub favorite_servers_count: usize,
    pub server_notes_count: usize,
    pub server_history_count: usize,
    pub included_studio_flags: bool,
}

struct TempDirGuard {
    path: PathBuf,
    armed: bool,
}

impl TempDirGuard {
    fn new(path: PathBuf) -> std::io::Result<Self> {
        fs::create_dir_all(&path)?;
        Ok(Self { path, armed: true })
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

pub struct BackupManager;

impl BackupManager {
    pub(crate) fn is_symlink_or_reparse_point(path: &Path) -> bool {
        let Ok(meta) = fs::symlink_metadata(path) else {
            return true;
        };
        if meta.file_type().is_symlink() {
            return true;
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
            if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
                return true;
            }
        }
        false
    }

    fn replace_zip_atomic(tmp_zip_path: &Path, zip_path: &Path) -> std::io::Result<()> {
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            use windows_sys::Win32::Storage::FileSystem::{
                MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
            };
            let src_w: Vec<u16> = tmp_zip_path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let dst_w: Vec<u16> = zip_path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let ok = unsafe {
                MoveFileExW(
                    src_w.as_ptr(),
                    dst_w.as_ptr(),
                    MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
                )
            };
            if ok != 0 {
                Ok(())
            } else {
                Err(std::io::Error::last_os_error())
            }
        }
        #[cfg(not(windows))]
        {
            fs::rename(tmp_zip_path, zip_path)
        }
    }

    pub fn export_full_backup(config: &AppConfig, zip_path: &Path) -> Result<BackupSummary, String> {
        let paths = BackupPaths::from_live_paths();
        let state = {
            let _lock = ConfigFileLock::acquire();
            AppState::load_raw_unlocked()
        };
        Self::export_full_backup_in(&paths, config, &state, zip_path)
    }

    pub fn export_full_backup_in(
        paths: &BackupPaths,
        config: &AppConfig,
        state: &AppState,
        zip_path: &Path,
    ) -> Result<BackupSummary, String> {
        if let Some(parent) = zip_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create destination folder: {}", e))?;
            }
        }

        let seq = BACKUP_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let orig_name = zip_path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("backup.zip");
        let tmp_zip_path = zip_path.with_file_name(format!(
            "{}.tmp.{}.{}",
            orig_name,
            std::process::id(),
            seq
        ));
        let prev_zip_path = zip_path.with_file_name(format!(
            "{}.prev.{}.{}",
            orig_name,
            std::process::id(),
            seq
        ));

        let res = Self::write_backup_zip_inner(paths, config, state, &tmp_zip_path);
        match res {
            Ok(summary) => {
                // Attempt single-step atomic replace first without deleting any existing archive
                if Self::replace_zip_atomic(&tmp_zip_path, zip_path).is_ok() {
                    return Ok(summary);
                }

                // Fallback swap: move existing destination aside to `.prev`, never pre-deleting it
                let had_prev = if zip_path.exists() {
                    let _ = fs::remove_file(&prev_zip_path);
                    fs::rename(zip_path, &prev_zip_path).is_ok()
                } else {
                    false
                };

                let finalize_res = fs::rename(&tmp_zip_path, zip_path).or_else(|e| {
                    fs::copy(&tmp_zip_path, zip_path)
                        .map(|_| ())
                        .map_err(|ce| {
                            std::io::Error::new(
                                ce.kind(),
                                format!("rename: {}; copy: {}", e, ce),
                            )
                        })
                });
                let _ = fs::remove_file(&tmp_zip_path);

                match finalize_res {
                    Ok(()) => {
                        if had_prev {
                            let _ = fs::remove_file(&prev_zip_path);
                        }
                        Ok(summary)
                    }
                    Err(err) => {
                        if had_prev {
                            let _ = fs::rename(&prev_zip_path, zip_path);
                        }
                        Err(format!("Failed to finalize backup archive: {}", err))
                    }
                }
            }
            Err(e) => {
                let _ = fs::remove_file(&tmp_zip_path);
                Err(e)
            }
        }
    }

    fn write_backup_zip_inner(
        paths: &BackupPaths,
        config: &AppConfig,
        state: &AppState,
        tmp_zip_path: &Path,
    ) -> Result<BackupSummary, String> {
        let file = File::create(tmp_zip_path)
            .map_err(|e| format!("Failed to create backup zip file: {}", e))?;
        let mut writer = ZipWriter::new(BufWriter::with_capacity(BACKUP_STREAM_BUF_SIZE, file));
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let mut copy_buf = vec![0u8; BACKUP_STREAM_BUF_SIZE];

        let mut summary = BackupSummary {
            favorite_servers_count: state.favorite_servers.len(),
            server_notes_count: state.server_notes.len(),
            server_history_count: state.server_history.len(),
            ..Default::default()
        };

        let mut manifest = BackupManifest {
            schema_version: 1,
            created_at_unix: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            oxidestrap_version: env!("CARGO_PKG_VERSION").to_string(),
            favorite_servers: state.favorite_servers.clone(),
            server_notes: state.server_notes.clone(),
            server_history: state.server_history.clone(),
            custom_assets: PortableCustomAssets::default(),
            remapped_paths: HashMap::new(),
        };

        let mut written_entries: HashSet<String> = HashSet::new();

        // 1. config.json
        let config_json = serde_json::to_string_pretty(config)
            .map_err(|e| format!("Failed to serialize AppConfig: {}", e))?;
        Self::zip_write_bytes(&mut writer, options, "config.json", config_json.as_bytes(), &mut written_entries)?;

        // 2. Bundle custom assets referenced by active AppConfig (including external theme/cursor files)
        let mut used_asset_names: HashSet<String> = HashSet::new();
        manifest.custom_assets.font = Self::bundle_custom_asset(
            &mut writer,
            options,
            config.custom_font_path.as_deref(),
            "font",
            &mut manifest.remapped_paths,
            &mut used_asset_names,
            &mut written_entries,
            &mut summary.custom_assets_count,
            &mut copy_buf,
        )?;
        manifest.custom_assets.sound = Self::bundle_custom_asset(
            &mut writer,
            options,
            config.custom_sound_path.as_deref(),
            "sound",
            &mut manifest.remapped_paths,
            &mut used_asset_names,
            &mut written_entries,
            &mut summary.custom_assets_count,
            &mut copy_buf,
        )?;
        manifest.custom_assets.cursor = Self::bundle_custom_asset(
            &mut writer,
            options,
            config.custom_cursor_path.as_deref(),
            "cursor",
            &mut manifest.remapped_paths,
            &mut used_asset_names,
            &mut written_entries,
            &mut summary.custom_assets_count,
            &mut copy_buf,
        )?;
        Self::bundle_external_theme_and_cursor_assets(
            &mut writer,
            options,
            paths,
            config,
            &mut manifest.remapped_paths,
            &mut used_asset_names,
            &mut written_entries,
            &mut summary.custom_assets_count,
            &mut copy_buf,
        )?;

        // 3 & 4. Snapshot studio_flags.json and profiles/*.json atomically under ConfigFileLock
        let (studio_flags_bytes, profile_snapshots): (Option<Vec<u8>>, Vec<(String, Vec<u8>)>) = {
            let _snapshot_lock = ConfigFileLock::acquire();
            let studio_bytes = if paths.studio_flags_file.is_file()
                && !Self::is_symlink_or_reparse_point(&paths.studio_flags_file)
            {
                Some(
                    fs::read(&paths.studio_flags_file)
                        .map_err(|e| format!("Failed to read studio_flags.json: {}", e))?,
                )
            } else {
                None
            };
            let mut profs = Vec::new();
            if paths.profiles_dir.is_dir() && !Self::is_symlink_or_reparse_point(&paths.profiles_dir)
            {
                let mut profile_files: Vec<PathBuf> = fs::read_dir(&paths.profiles_dir)
                    .map_err(|e| format!("Failed to read profiles directory: {}", e))?
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| {
                        !Self::is_symlink_or_reparse_point(p)
                            && p.is_file()
                            && p.extension()
                                .and_then(|ext| ext.to_str())
                                .map_or(false, |ext| ext.eq_ignore_ascii_case("json"))
                    })
                    .collect();
                profile_files.sort();
                for prof_path in profile_files {
                    if let Some(fname) = prof_path.file_name().and_then(|n| n.to_str()) {
                        let bytes = fs::read(&prof_path)
                            .map_err(|e| format!("Failed to read profile {:?}: {}", prof_path, e))?;
                        profs.push((fname.to_string(), bytes));
                    }
                }
            }
            (studio_bytes, profs)
        };

        if let Some(studio_bytes) = studio_flags_bytes {
            Self::zip_write_bytes(
                &mut writer,
                options,
                "studio_flags.json",
                &studio_bytes,
                &mut written_entries,
            )?;
            summary.included_studio_flags = true;
        }

        for (fname, bytes) in profile_snapshots {
            if let Ok(prof_cfg) = serde_json::from_slice::<AppConfig>(&bytes) {
                Self::bundle_custom_asset(
                    &mut writer,
                    options,
                    prof_cfg.custom_font_path.as_deref(),
                    "font",
                    &mut manifest.remapped_paths,
                    &mut used_asset_names,
                    &mut written_entries,
                    &mut summary.custom_assets_count,
                    &mut copy_buf,
                )?;
                Self::bundle_custom_asset(
                    &mut writer,
                    options,
                    prof_cfg.custom_sound_path.as_deref(),
                    "sound",
                    &mut manifest.remapped_paths,
                    &mut used_asset_names,
                    &mut written_entries,
                    &mut summary.custom_assets_count,
                    &mut copy_buf,
                )?;
                Self::bundle_custom_asset(
                    &mut writer,
                    options,
                    prof_cfg.custom_cursor_path.as_deref(),
                    "cursor",
                    &mut manifest.remapped_paths,
                    &mut used_asset_names,
                    &mut written_entries,
                    &mut summary.custom_assets_count,
                    &mut copy_buf,
                )?;
                Self::bundle_external_theme_and_cursor_assets(
                    &mut writer,
                    options,
                    paths,
                    &prof_cfg,
                    &mut manifest.remapped_paths,
                    &mut used_asset_names,
                    &mut written_entries,
                    &mut summary.custom_assets_count,
                    &mut copy_buf,
                )?;
            }
            let entry_name = format!("profiles/{}", fname);
            Self::zip_write_bytes(&mut writer, options, &entry_name, &bytes, &mut written_entries)?;
            summary.profiles_count += 1;
        }

        // 5. mods/ (packs/, content/, ClientSettings/)
        if paths.mods_dir.is_dir() && !Self::is_symlink_or_reparse_point(&paths.mods_dir) {
            Self::export_mods_tree(
                &mut writer,
                options,
                &paths.mods_dir,
                &paths.mods_dir,
                &mut written_entries,
                &mut summary.mod_files_count,
                &mut copy_buf,
                0,
            )?;
        }

        // 5b. themes/ (custom theme background images & animated GIFs)
        if paths.themes_dir.is_dir() && !Self::is_symlink_or_reparse_point(&paths.themes_dir) {
            Self::export_dir_tree_under_prefix(
                &mut writer,
                options,
                &paths.themes_dir,
                &paths.themes_dir,
                "themes",
                &mut written_entries,
                &mut summary.custom_assets_count,
                &mut copy_buf,
                0,
            )?;
        }

        // 5c. cursors/ (saved custom multi-state cursor theme files)
        if paths.cursors_dir.is_dir() && !Self::is_symlink_or_reparse_point(&paths.cursors_dir) {
            Self::export_dir_tree_under_prefix(
                &mut writer,
                options,
                &paths.cursors_dir,
                &paths.cursors_dir,
                "cursors",
                &mut written_entries,
                &mut summary.custom_assets_count,
                &mut copy_buf,
                0,
            )?;
        }

        // 6. backup_manifest.json
        let manifest_json = serde_json::to_string_pretty(&manifest)
            .map_err(|e| format!("Failed to serialize backup manifest: {}", e))?;
        Self::zip_write_bytes(
            &mut writer,
            options,
            "backup_manifest.json",
            manifest_json.as_bytes(),
            &mut written_entries,
        )?;

        let mut buf_writer = writer
            .finish()
            .map_err(|e| format!("Failed to finalize backup zip archive: {}", e))?;
        buf_writer
            .flush()
            .map_err(|e| format!("Failed to flush backup zip archive: {}", e))?;
        Ok(summary)
    }

    fn zip_write_bytes<W: Write + Seek>(
        writer: &mut ZipWriter<W>,
        options: SimpleFileOptions,
        entry_name: &str,
        bytes: &[u8],
        written: &mut HashSet<String>,
    ) -> Result<(), String> {
        let norm = entry_name.replace('\\', "/");
        if !written.insert(norm.clone()) {
            return Ok(());
        }
        writer
            .start_file(&norm, options)
            .map_err(|e| format!("Failed to start zip entry {}: {}", norm, e))?;
        writer
            .write_all(bytes)
            .map_err(|e| format!("Failed to write zip entry {}: {}", norm, e))?;
        Ok(())
    }

    fn zip_write_file_streaming<W: Write + Seek>(
        writer: &mut ZipWriter<W>,
        options: SimpleFileOptions,
        entry_name: &str,
        src_path: &Path,
        written: &mut HashSet<String>,
        copy_buf: &mut [u8],
    ) -> Result<(), String> {
        let norm = entry_name.replace('\\', "/");
        if !written.insert(norm.clone()) {
            return Ok(());
        }
        let mut src = File::open(src_path)
            .map_err(|e| format!("Failed to open file {:?} for backup: {}", src_path, e))?;
        writer
            .start_file(&norm, options)
            .map_err(|e| format!("Failed to start zip entry {}: {}", norm, e))?;
        loop {
            let n = match src.read(copy_buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    return Err(format!("Failed to read file {:?} for backup: {}", src_path, e));
                }
            };
            writer
                .write_all(&copy_buf[..n])
                .map_err(|e| format!("Failed to write zip entry {}: {}", norm, e))?;
        }
        Ok(())
    }

    fn sanitize_single_filename(raw: &str, fallback: &str) -> String {
        let mut out = String::new();
        for ch in raw.chars() {
            if ch.is_ascii_alphanumeric() || ch == '.' || ch == '_' || ch == '-' || ch == ' ' {
                out.push(if ch == ' ' { '_' } else { ch });
            }
        }
        let trimmed = out.trim_matches(|c| c == '.' || c == '_' || c == '-');
        if trimmed.is_empty() || Self::is_windows_reserved_name(trimmed) {
            fallback.to_string()
        } else {
            trimmed.to_string()
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn bundle_external_theme_and_cursor_assets<W: Write + Seek>(
        writer: &mut ZipWriter<W>,
        options: SimpleFileOptions,
        paths: &BackupPaths,
        cfg: &AppConfig,
        remapped_paths: &mut HashMap<String, String>,
        used_names: &mut HashSet<String>,
        written_entries: &mut HashSet<String>,
        count: &mut usize,
        copy_buf: &mut [u8],
    ) -> Result<(), String> {
        let canon_themes = paths.themes_dir.canonicalize().ok();
        let canon_cursors = paths.cursors_dir.canonicalize().ok();

        for ct in &cfg.custom_themes {
            if let Some(raw) = ct.background_media.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                let p = Path::new(raw);
                if p.is_absolute() && p.is_file() && !Self::is_symlink_or_reparse_point(p) {
                    let already_in_themes = canon_themes.as_ref().map_or(false, |td| {
                        p.canonicalize().map_or(false, |cp| cp.starts_with(td))
                    });
                    if !already_in_themes {
                        Self::bundle_custom_asset(
                            writer,
                            options,
                            Some(raw),
                            "theme",
                            remapped_paths,
                            used_names,
                            written_entries,
                            count,
                            copy_buf,
                        )?;
                    }
                }
            }
        }

        for cct in &cfg.custom_cursor_themes {
            for role in crate::config::CursorRole::ALL {
                if let Some(raw) = cct
                    .slot(role)
                    .path
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let p = Path::new(raw);
                    if p.is_absolute() && p.is_file() && !Self::is_symlink_or_reparse_point(p) {
                        let already_in_cursors = canon_cursors.as_ref().map_or(false, |cd| {
                            p.canonicalize().map_or(false, |cp| cp.starts_with(cd))
                        });
                        if !already_in_cursors {
                            Self::bundle_custom_asset(
                                writer,
                                options,
                                Some(raw),
                                "cursor",
                                remapped_paths,
                                used_names,
                                written_entries,
                                count,
                                copy_buf,
                            )?;
                        }
                    }
                }
            }
        }

        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn bundle_custom_asset<W: Write + Seek>(
        writer: &mut ZipWriter<W>,
        options: SimpleFileOptions,
        raw_path: Option<&str>,
        kind: &str,
        remapped_paths: &mut HashMap<String, String>,
        used_names: &mut HashSet<String>,
        written_entries: &mut HashSet<String>,
        count: &mut usize,
        copy_buf: &mut [u8],
    ) -> Result<Option<String>, String> {
        let Some(path_str) = raw_path.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(None);
        };
        if let Some(existing_archive_rel) = remapped_paths.get(path_str) {
            return Ok(Some(existing_archive_rel.clone()));
        }
        let src = Path::new(path_str);
        if Self::is_symlink_or_reparse_point(src)
            || !src.is_file()
            || Self::is_blocked_binary_ext(src)
        {
            return Ok(None);
        }
        let raw_name = src
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("custom_asset.bin");
        let clean_name = Self::sanitize_single_filename(raw_name, &format!("{}_asset.bin", kind));

        let mut candidate = format!("assets/custom/{}/{}", kind, clean_name);
        let mut idx = 1usize;
        while used_names.contains(&candidate.to_ascii_lowercase()) {
            candidate = format!("assets/custom/{}/{}_{}", kind, idx, clean_name);
            idx += 1;
        }
        used_names.insert(candidate.to_ascii_lowercase());

        Self::zip_write_file_streaming(writer, options, &candidate, src, written_entries, copy_buf)?;
        remapped_paths.insert(path_str.to_string(), candidate.clone());
        *count += 1;
        Ok(Some(candidate))
    }

    #[allow(clippy::too_many_arguments)]
    fn export_mods_tree<W: Write + Seek>(
        writer: &mut ZipWriter<W>,
        options: SimpleFileOptions,
        mods_root: &Path,
        current_dir: &Path,
        written_entries: &mut HashSet<String>,
        mod_files_count: &mut usize,
        copy_buf: &mut [u8],
        depth: usize,
    ) -> Result<(), String> {
        if depth >= MAX_BACKUP_RECURSION_DEPTH {
            return Ok(());
        }
        let mut entries: Vec<PathBuf> = fs::read_dir(current_dir)
            .map_err(|e| format!("Failed to scan mods dir {:?}: {}", current_dir, e))?
            .flatten()
            .map(|e| e.path())
            .collect();
        entries.sort();

        for path in entries {
            if Self::is_symlink_or_reparse_point(&path) {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                Self::export_mods_tree(
                    writer,
                    options,
                    mods_root,
                    &path,
                    written_entries,
                    mod_files_count,
                    copy_buf,
                    depth + 1,
                )?;
            } else if meta.is_file() {
                if Self::is_blocked_binary_ext(&path)
                    || crate::mods::asset_manager::AssetModManager::is_corrupt_placeholder(&path)
                {
                    continue;
                }
                if let Ok(rel) = path.strip_prefix(mods_root) {
                    let rel_str = rel.to_string_lossy().replace('\\', "/");
                    let entry_name = format!("mods/{}", rel_str);
                    Self::zip_write_file_streaming(
                        writer,
                        options,
                        &entry_name,
                        &path,
                        written_entries,
                        copy_buf,
                    )?;
                    *mod_files_count += 1;
                }
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn export_dir_tree_under_prefix<W: Write + Seek>(
        writer: &mut ZipWriter<W>,
        options: SimpleFileOptions,
        root: &Path,
        current_dir: &Path,
        zip_prefix: &str,
        written_entries: &mut HashSet<String>,
        files_count: &mut usize,
        copy_buf: &mut [u8],
        depth: usize,
    ) -> Result<(), String> {
        if depth >= MAX_BACKUP_RECURSION_DEPTH {
            return Ok(());
        }
        let mut entries: Vec<PathBuf> = fs::read_dir(current_dir)
            .map_err(|e| format!("Failed to scan {} dir {:?}: {}", zip_prefix, current_dir, e))?
            .flatten()
            .map(|e| e.path())
            .collect();
        entries.sort();

        for path in entries {
            if Self::is_symlink_or_reparse_point(&path) {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                Self::export_dir_tree_under_prefix(
                    writer,
                    options,
                    root,
                    &path,
                    zip_prefix,
                    written_entries,
                    files_count,
                    copy_buf,
                    depth + 1,
                )?;
            } else if meta.is_file() {
                if Self::is_blocked_binary_ext(&path) {
                    continue;
                }
                if let Ok(rel) = path.strip_prefix(root) {
                    let rel_str = rel.to_string_lossy().replace('\\', "/");
                    let entry_name = format!("{}/{}", zip_prefix, rel_str);
                    Self::zip_write_file_streaming(
                        writer,
                        options,
                        &entry_name,
                        &path,
                        written_entries,
                        copy_buf,
                    )?;
                    *files_count += 1;
                }
            }
        }
        Ok(())
    }

    fn extract_backup_entry_streaming_bounded<R: Read>(
        entry: &mut R,
        out_path: &Path,
        rel: &Path,
        copy_buf: &mut [u8],
        max_entry_bytes: u64,
        max_total_bytes: u64,
        extracted_total: &mut u64,
    ) -> Result<(), String> {
        let out_file = File::create(out_path)
            .map_err(|e| format!("Failed to stage extracted file {:?}: {}", rel, e))?;
        let mut writer = BufWriter::with_capacity(BACKUP_STREAM_BUF_SIZE, out_file);
        let mut entry_written: u64 = 0;

        loop {
            let n = match entry.read(copy_buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(format!("Failed to extract zip entry {:?}: {}", rel, e)),
            };
            entry_written = entry_written.saturating_add(n as u64);
            if entry_written > max_entry_bytes {
                return Err(format!(
                    "Backup entry {:?} exceeded size limit during decompression.",
                    rel
                ));
            }
            *extracted_total = extracted_total.saturating_add(n as u64);
            if *extracted_total > max_total_bytes {
                return Err(
                    "Backup archive exceeded total uncompressed size limit during extraction."
                        .to_string(),
                );
            }
            writer
                .write_all(&copy_buf[..n])
                .map_err(|e| format!("Failed to stage extracted file {:?}: {}", rel, e))?;
        }

        writer
            .flush()
            .map_err(|e| format!("Failed to flush staged file {:?}: {}", rel, e))
    }

    pub fn import_full_backup(
        current_config: &AppConfig,
        zip_path: &Path,
    ) -> Result<(AppConfig, AppState, BackupSummary), String> {
        let paths = BackupPaths::from_live_paths();
        Self::import_full_backup_in(&paths, current_config, zip_path)
    }

    pub fn import_full_backup_in(
        paths: &BackupPaths,
        current_config: &AppConfig,
        zip_path: &Path,
    ) -> Result<(AppConfig, AppState, BackupSummary), String> {
        if !zip_path.is_file() {
            return Err(format!("Backup archive not found: {}", zip_path.display()));
        }

        let file = File::open(zip_path)
            .map_err(|e| format!("Failed to open backup archive {:?}: {}", zip_path, e))?;
        let mut archive = ZipArchive::new(BufReader::with_capacity(BACKUP_STREAM_BUF_SIZE, file))
            .map_err(|e| format!("Invalid or corrupted .zip archive: {}", e))?;

        if archive.len() > MAX_BACKUP_ENTRIES {
            return Err(format!(
                "Backup archive exceeds maximum entry count ({} > {}).",
                archive.len(),
                MAX_BACKUP_ENTRIES
            ));
        }

        // Phase 1: Strict validation pass with ZERO disk writes
        let mut declared_total: u64 = 0;
        let mut validated_entries: Vec<(usize, Option<PathBuf>)> = Vec::with_capacity(archive.len());

        for i in 0..archive.len() {
            let entry = archive
                .by_index(i)
                .map_err(|e| format!("Failed to inspect zip entry {}: {}", i, e))?;
            let raw_name = entry.name().to_string();
            let unix_mode = entry.unix_mode();
            let entry_size = entry.size();
            let is_dir = entry.is_dir();

            if entry_size > MAX_BACKUP_ENTRY_BYTES {
                return Err(format!(
                    "Backup entry '{}' exceeds maximum single-file size.",
                    raw_name
                ));
            }
            declared_total = declared_total.saturating_add(entry_size);
            if declared_total > MAX_BACKUP_TOTAL_BYTES {
                return Err("Backup archive exceeds maximum uncompressed size limit (512 MB).".to_string());
            }

            let validated_rel =
                Self::validate_zip_entry_path(&raw_name, unix_mode, entry.enclosed_name().as_deref())?;
            if is_dir {
                validated_entries.push((i, None));
            } else {
                validated_entries.push((i, Some(validated_rel)));
            }
        }

        fs::create_dir_all(&paths.oxidestrap_dir)
            .map_err(|e| format!("Failed to create target OxideStrap directory: {}", e))?;

        let seq = BACKUP_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let staging_guard = TempDirGuard::new(paths.oxidestrap_dir.join(format!(
            ".backup_staging_{}_{}",
            std::process::id(),
            seq
        )))
        .map_err(|e| format!("Failed to create staging directory: {}", e))?;
        let staging_dir = &staging_guard.path;

        // Phase 2: Bounded streaming extraction into staging_dir (constant 64 KB buffer)
        let mut extracted_total: u64 = 0;
        let mut copy_buf = vec![0u8; BACKUP_STREAM_BUF_SIZE];
        for (idx, rel_opt) in validated_entries {
            let Some(rel) = rel_opt else {
                continue;
            };
            let mut entry = archive
                .by_index(idx)
                .map_err(|e| format!("Failed to read zip entry {}: {}", idx, e))?;
            let out_path = staging_dir.join(&rel);
            if !out_path.starts_with(staging_dir) {
                return Err(format!("Path traversal blocked for entry {:?}", rel));
            }
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create staging dir {:?}: {}", parent, e))?;
            }
            Self::extract_backup_entry_streaming_bounded(
                &mut entry,
                &out_path,
                &rel,
                &mut copy_buf,
                MAX_BACKUP_ENTRY_BYTES,
                MAX_BACKUP_TOTAL_BYTES,
                &mut extracted_total,
            )?;
        }

        // Phase 3: Parse & validate JSON payloads + remap custom asset paths inside staging_dir
        let staged_config_path = staging_dir.join("config.json");
        if !staged_config_path.is_file() {
            return Err("Backup archive is missing required config.json.".to_string());
        }
        let raw_cfg = fs::read_to_string(&staged_config_path)
            .map_err(|e| format!("Failed to read staged config.json: {}", e))?;
        let mut imported_config: AppConfig = serde_json::from_str(&raw_cfg)
            .map_err(|e| format!("Invalid config.json inside backup archive: {}", e))?;

        let staged_manifest_path = staging_dir.join("backup_manifest.json");
        let has_manifest = staged_manifest_path.is_file();
        let manifest: BackupManifest = if has_manifest {
            let raw_manifest = fs::read_to_string(&staged_manifest_path)
                .map_err(|e| format!("Failed to read backup_manifest.json: {}", e))?;
            serde_json::from_str(&raw_manifest)
                .map_err(|e| format!("Invalid backup_manifest.json inside backup archive: {}", e))?
        } else {
            BackupManifest::default()
        };

        let staged_studio_path = staging_dir.join("studio_flags.json");
        let has_studio_flags = staged_studio_path.is_file();
        if has_studio_flags {
            let raw_studio = fs::read_to_string(&staged_studio_path)
                .map_err(|e| format!("Failed to read staged studio_flags.json: {}", e))?;
            let cleaned = crate::fastflags::manager::FastFlagManager::strip_json_comments(&raw_studio);
            serde_json::from_str::<serde_json::Value>(&cleaned)
                .map_err(|e| format!("Invalid studio_flags.json inside backup archive: {}", e))?;
        }

        // Unconditionally preserve host-bound supply-chain & identity metadata
        imported_config.github_repo = current_config.github_repo.clone();
        imported_config.discord_client_id = current_config.discord_client_id.clone();
        imported_config.donation_url = current_config.donation_url.clone();
        // Preserve the host user's crash reporting privacy choices so importing a shared
        // backup never overrides local crash capture or auto-send opt-out.
        imported_config.enable_crash_reports = current_config.enable_crash_reports;
        imported_config.auto_send_crash_reports = current_config.auto_send_crash_reports;
        imported_config.auto_send_crash_reports_migrated_v2 =
            current_config.auto_send_crash_reports_migrated_v2;

        // Remap custom asset paths for active AppConfig
        Self::remap_config_custom_assets(
            &mut imported_config,
            paths,
            staging_dir,
            &manifest,
            true,
        );

        let updated_cfg_json = serde_json::to_string_pretty(&imported_config)
            .map_err(|e| format!("Failed to serialize restored AppConfig: {}", e))?;
        fs::write(&staged_config_path, &updated_cfg_json)
            .map_err(|e| format!("Failed to update staged config.json: {}", e))?;

        // Validate and remap profiles/*.json
        let staged_profiles_dir = staging_dir.join("profiles");
        let mut profiles_count = 0usize;
        if staged_profiles_dir.is_dir() {
            for entry in fs::read_dir(&staged_profiles_dir)
                .map_err(|e| format!("Failed to read staged profiles: {}", e))?
                .flatten()
            {
                let p = entry.path();
                if p.is_file()
                    && p.extension()
                        .and_then(|ext| ext.to_str())
                        .map_or(false, |ext| ext.eq_ignore_ascii_case("json"))
                {
                    let raw_prof = fs::read_to_string(&p)
                        .map_err(|e| format!("Failed to read staged profile {:?}: {}", p, e))?;
                    let mut prof_cfg: AppConfig = serde_json::from_str(&raw_prof)
                        .map_err(|e| format!("Invalid profile JSON {:?}: {}", p.file_name(), e))?;
                    prof_cfg.github_repo = current_config.github_repo.clone();
                    prof_cfg.discord_client_id = current_config.discord_client_id.clone();
                    prof_cfg.donation_url = current_config.donation_url.clone();
                    prof_cfg.enable_crash_reports = current_config.enable_crash_reports;
                    prof_cfg.auto_send_crash_reports = current_config.auto_send_crash_reports;
                    prof_cfg.auto_send_crash_reports_migrated_v2 =
                        current_config.auto_send_crash_reports_migrated_v2;
                    Self::remap_config_custom_assets(
                        &mut prof_cfg,
                        paths,
                        staging_dir,
                        &manifest,
                        false,
                    );
                    let prof_json = serde_json::to_string_pretty(&prof_cfg)
                        .map_err(|e| format!("Failed to serialize remapped profile {:?}: {}", p, e))?;
                    fs::write(&p, prof_json)
                        .map_err(|e| format!("Failed to write remapped profile {:?}: {}", p, e))?;
                    profiles_count += 1;
                }
            }
        }

        let staged_mods_dir = staging_dir.join("mods");
        let mod_files_count = Self::count_files_recursive(&staged_mods_dir, 0);
        let custom_assets_count =
            Self::count_files_recursive(&staging_dir.join("assets").join("custom"), 0)
                + Self::count_files_recursive(&staging_dir.join("themes"), 0)
                + Self::count_files_recursive(&staging_dir.join("cursors"), 0);

        // Phase 4: Hold ConfigFileLock ONLY for live snapshot, commit, and rollback
        let _commit_lock = ConfigFileLock::acquire();

        // Merge portable user state onto existing host AppState (preserving machine-local caches)
        let mut restored_state = Self::load_state_from_path(&paths.state_file);
        // Clear any stale auto-profile restore snapshot so a prior pre-restore config never overwrites the imported config
        restored_state.auto_profile_restore = None;
        if has_manifest {
            restored_state.favorite_servers = manifest.favorite_servers.clone();
            restored_state.server_notes = manifest.server_notes.clone();
            restored_state.server_history = manifest.server_history.clone();
            if restored_state.server_history.len() > AppState::MAX_SERVER_HISTORY {
                restored_state
                    .server_history
                    .sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
                while restored_state.server_history.len() > AppState::MAX_SERVER_HISTORY {
                    if let Some(drop_idx) = restored_state
                        .server_history
                        .iter()
                        .rposition(|e| !restored_state.favorite_servers.contains(&e.stable_id()))
                    {
                        restored_state.server_history.remove(drop_idx);
                    } else {
                        restored_state.server_history.pop();
                    }
                }
            }
        }

        let mut rollback_guard = TempDirGuard::new(paths.oxidestrap_dir.join(format!(
            ".backup_rollback_{}_{}",
            std::process::id(),
            seq
        )))
        .map_err(|e| format!("Failed to create rollback snapshot directory: {}", e))?;
        let rollback_dir = rollback_guard.path.clone();

        Self::snapshot_live_targets(paths, &rollback_dir)
            .map_err(|e| format!("Failed to snapshot live files before restore: {}", e))?;

        if let Err(commit_err) = Self::commit_staged_backup(
            paths,
            staging_dir,
            &updated_cfg_json,
            &restored_state,
            has_studio_flags,
        ) {
            return match Self::restore_from_rollback(paths, &rollback_dir) {
                Ok(()) => Err(format!(
                    "Backup restore failed and was rolled back cleanly: {}",
                    commit_err
                )),
                Err(rb_err) => {
                    rollback_guard.disarm();
                    Err(format!(
                        "Backup restore failed ({}) AND rollback encountered an error ({}). Your pre-restore snapshot has been preserved at: {}",
                        commit_err,
                        rb_err,
                        rollback_dir.display()
                    ))
                }
            };
        }

        let summary = BackupSummary {
            profiles_count,
            mod_files_count,
            custom_assets_count,
            favorite_servers_count: restored_state.favorite_servers.len(),
            server_notes_count: restored_state.server_notes.len(),
            server_history_count: restored_state.server_history.len(),
            included_studio_flags: has_studio_flags,
        };

        Ok((imported_config, restored_state, summary))
    }

    fn is_unc_or_absolute_foreign_path(raw: &str) -> bool {
        let t = raw.trim();
        if t.is_empty() || t.contains('\0') {
            return true;
        }
        if t.starts_with("\\\\") || t.starts_with("//") || t.starts_with('\\') || t.starts_with('/') {
            return true;
        }
        let bytes = t.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return true;
        }
        if Path::new(t).is_absolute() {
            return true;
        }
        if t.split(|c| c == '/' || c == '\\').any(|seg| seg.trim() == "..")
            || Path::new(t)
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return true;
        }
        false
    }

    fn remap_config_custom_assets(
        cfg: &mut AppConfig,
        paths: &BackupPaths,
        staging_dir: &Path,
        manifest: &BackupManifest,
        use_manifest_slot_fallback: bool,
    ) {
        let resolve_mapped_only = |orig: &Option<String>, slot: &Option<String>| -> Option<String> {
            let archive_rel = orig
                .as_deref()
                .and_then(|s| manifest.remapped_paths.get(s.trim()).cloned())
                .or_else(|| if use_manifest_slot_fallback { slot.clone() } else { None });
            if let Some(rel_str) = archive_rel {
                if let Ok(rel_path) = Self::validate_archive_subpath(&rel_str) {
                    let norm_lower = rel_path
                        .to_string_lossy()
                        .replace('\\', "/")
                        .to_ascii_lowercase();
                    // Restrict remapped custom asset targets strictly under `assets/custom/`
                    if norm_lower.starts_with("assets/custom/") && staging_dir.join(&rel_path).is_file() {
                        return Some(paths.oxidestrap_dir.join(&rel_path).to_string_lossy().into_owned());
                    }
                }
            }
            None
        };

        let resolve = |orig: &Option<String>, slot: &Option<String>| -> Option<String> {
            if let Some(mapped) = resolve_mapped_only(orig, slot) {
                return Some(mapped);
            }
            match orig {
                Some(raw) if Self::is_unc_or_absolute_foreign_path(raw) => None,
                other => other.clone(),
            }
        };

        cfg.custom_font_path = resolve(&cfg.custom_font_path, &manifest.custom_assets.font);
        cfg.custom_sound_path = resolve(&cfg.custom_sound_path, &manifest.custom_assets.sound);
        cfg.custom_cursor_path = resolve(&cfg.custom_cursor_path, &manifest.custom_assets.cursor);
        for ct in &mut cfg.custom_themes {
            if let Some(ref raw) = ct.background_media {
                if let Some(mapped) = resolve_mapped_only(&Some(raw.clone()), &None) {
                    ct.background_media = Some(mapped);
                } else if Self::is_unc_or_absolute_foreign_path(raw) {
                    ct.background_media = None;
                }
            }
        }
        for cct in &mut cfg.custom_cursor_themes {
            for role in crate::config::CursorRole::ALL {
                let slot = cct.slot_mut(role);
                if let Some(ref raw) = slot.path {
                    if let Some(mapped) = resolve_mapped_only(&Some(raw.clone()), &None) {
                        slot.path = Some(mapped);
                    } else if Self::is_unc_or_absolute_foreign_path(raw) {
                        slot.path = None;
                    }
                }
            }
        }
    }

    fn load_state_from_path(path: &Path) -> AppState {
        if path.is_file() {
            if let Ok(raw) = fs::read_to_string(path) {
                if let Ok(state) = serde_json::from_str::<AppState>(&raw) {
                    return state;
                }
            }
        }
        AppState::default()
    }

    fn count_files_recursive(dir: &Path, depth: usize) -> usize {
        if depth >= MAX_BACKUP_RECURSION_DEPTH || !dir.is_dir() || Self::is_symlink_or_reparse_point(dir) {
            return 0;
        }
        let mut count = 0usize;
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if Self::is_symlink_or_reparse_point(&p) {
                    continue;
                }
                if let Ok(meta) = fs::symlink_metadata(&p) {
                    if meta.is_dir() {
                        count += Self::count_files_recursive(&p, depth + 1);
                    } else if meta.is_file() {
                        count += 1;
                    }
                }
            }
        }
        count
    }

    fn snapshot_live_targets(paths: &BackupPaths, rollback_dir: &Path) -> std::io::Result<()> {
        if paths.config_file.is_file() {
            fs::copy(&paths.config_file, rollback_dir.join("config.json"))?;
        }
        if paths.config_backup_file.is_file() {
            fs::copy(&paths.config_backup_file, rollback_dir.join("config.json.bak"))?;
        }
        if paths.state_file.is_file() {
            fs::copy(&paths.state_file, rollback_dir.join("state.json"))?;
        }
        if paths.studio_flags_file.is_file() {
            fs::copy(&paths.studio_flags_file, rollback_dir.join("studio_flags.json"))?;
        }
        if paths.profiles_dir.is_dir() {
            Self::copy_dir_recursive(&paths.profiles_dir, &rollback_dir.join("profiles"))?;
        }
        if paths.mods_dir.is_dir() {
            Self::copy_dir_recursive(&paths.mods_dir, &rollback_dir.join("mods"))?;
        }
        if paths.themes_dir.is_dir() {
            Self::copy_dir_recursive(&paths.themes_dir, &rollback_dir.join("themes"))?;
        }
        if paths.cursors_dir.is_dir() {
            Self::copy_dir_recursive(&paths.cursors_dir, &rollback_dir.join("cursors"))?;
        }
        let live_custom_assets = paths.oxidestrap_dir.join("assets").join("custom");
        if live_custom_assets.is_dir() {
            Self::copy_dir_recursive(
                &live_custom_assets,
                &rollback_dir.join("assets").join("custom"),
            )?;
        }
        Ok(())
    }

    fn commit_staged_backup(
        paths: &BackupPaths,
        staging_dir: &Path,
        config_json: &str,
        restored_state: &AppState,
        has_studio_flags: bool,
    ) -> Result<(), String> {
        // 1. Replace profiles/
        if paths.profiles_dir.exists() {
            fs::remove_dir_all(&paths.profiles_dir).map_err(|e| e.to_string())?;
        }
        fs::create_dir_all(&paths.profiles_dir).map_err(|e| e.to_string())?;
        let staged_profiles = staging_dir.join("profiles");
        if staged_profiles.is_dir() {
            Self::copy_dir_recursive(&staged_profiles, &paths.profiles_dir)
                .map_err(|e| e.to_string())?;
        }

        // 2. Replace mods/
        if paths.mods_dir.exists() {
            fs::remove_dir_all(&paths.mods_dir).map_err(|e| e.to_string())?;
        }
        fs::create_dir_all(paths.mods_dir.join("packs")).map_err(|e| e.to_string())?;
        fs::create_dir_all(paths.mods_dir.join("content").join("sounds"))
            .map_err(|e| e.to_string())?;
        fs::create_dir_all(paths.mods_dir.join("content").join("textures"))
            .map_err(|e| e.to_string())?;
        fs::create_dir_all(paths.mods_dir.join("content").join("fonts"))
            .map_err(|e| e.to_string())?;
        fs::create_dir_all(paths.mods_dir.join("ClientSettings")).map_err(|e| e.to_string())?;
        let staged_mods = staging_dir.join("mods");
        if staged_mods.is_dir() {
            Self::copy_dir_recursive(&staged_mods, &paths.mods_dir).map_err(|e| e.to_string())?;
        }

        // 3. Replace assets/custom/
        let live_custom_assets = paths.oxidestrap_dir.join("assets").join("custom");
        if live_custom_assets.exists() {
            fs::remove_dir_all(&live_custom_assets).map_err(|e| e.to_string())?;
        }
        let staged_custom_assets = staging_dir.join("assets").join("custom");
        if staged_custom_assets.is_dir() {
            Self::copy_dir_recursive(&staged_custom_assets, &live_custom_assets)
                .map_err(|e| e.to_string())?;
        }

        // 3b. Replace themes/
        if paths.themes_dir.exists() {
            fs::remove_dir_all(&paths.themes_dir).map_err(|e| e.to_string())?;
        }
        fs::create_dir_all(&paths.themes_dir).map_err(|e| e.to_string())?;
        let staged_themes = staging_dir.join("themes");
        if staged_themes.is_dir() {
            Self::copy_dir_recursive(&staged_themes, &paths.themes_dir)
                .map_err(|e| e.to_string())?;
        }

        // 3c. Replace cursors/
        if paths.cursors_dir.exists() {
            fs::remove_dir_all(&paths.cursors_dir).map_err(|e| e.to_string())?;
        }
        fs::create_dir_all(&paths.cursors_dir).map_err(|e| e.to_string())?;
        let staged_cursors = staging_dir.join("cursors");
        if staged_cursors.is_dir() {
            Self::copy_dir_recursive(&staged_cursors, &paths.cursors_dir)
                .map_err(|e| e.to_string())?;
        }

        // 4. Write studio_flags.json (or remove stale if not present in backup)
        if has_studio_flags {
            let studio_raw = fs::read_to_string(staging_dir.join("studio_flags.json"))
                .map_err(|e| e.to_string())?;
            atomic_write_file_strict(&paths.studio_flags_file, &studio_raw)?;
        } else if paths.studio_flags_file.is_file() {
            fs::remove_file(&paths.studio_flags_file).map_err(|e| e.to_string())?;
        }

        // 5. Write config.json, config.json.bak, and state.json strictly atomically
        atomic_write_file_strict(&paths.config_file, config_json)?;
        atomic_write_file_strict(&paths.config_backup_file, config_json)?;

        let mut disk_state = restored_state.clone();
        disk_state.last_server_ip = None;
        disk_state.last_server_location = None;
        disk_state.last_server_ping = None;
        disk_state.server_status = crate::config::ServerStatus::NotRunning;
        let state_json = serde_json::to_string_pretty(&disk_state).map_err(|e| e.to_string())?;
        atomic_write_file_strict(&paths.state_file, &state_json)?;

        Ok(())
    }

    fn restore_file_from_rollback(src_rb: &Path, dst: &Path, delete_if_absent: bool) -> Result<(), String> {
        if src_rb.is_file() {
            let rb_bytes = fs::read(src_rb).map_err(|e| e.to_string())?;
            if dst.is_file() {
                if let Ok(cur_bytes) = fs::read(dst) {
                    if cur_bytes == rb_bytes {
                        return Ok(());
                    }
                }
            }
            let s = String::from_utf8(rb_bytes).map_err(|e| e.to_string())?;
            atomic_write_file_strict(dst, &s)
        } else if delete_if_absent && dst.is_file() {
            fs::remove_file(dst).map_err(|e| e.to_string())
        } else {
            Ok(())
        }
    }

    fn restore_from_rollback(paths: &BackupPaths, rollback_dir: &Path) -> Result<(), String> {
        let mut first_err: Option<String> = None;
        let mut record_err = |res: Result<(), String>| {
            if let Err(e) = res {
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
        };

        record_err(Self::restore_file_from_rollback(
            &rollback_dir.join("config.json"),
            &paths.config_file,
            true,
        ));
        record_err(Self::restore_file_from_rollback(
            &rollback_dir.join("config.json.bak"),
            &paths.config_backup_file,
            true,
        ));
        record_err(Self::restore_file_from_rollback(
            &rollback_dir.join("state.json"),
            &paths.state_file,
            false,
        ));
        record_err(Self::restore_file_from_rollback(
            &rollback_dir.join("studio_flags.json"),
            &paths.studio_flags_file,
            true,
        ));

        if paths.profiles_dir.exists() {
            let _ = fs::remove_dir_all(&paths.profiles_dir);
        }
        if rollback_dir.join("profiles").is_dir() {
            record_err(
                Self::copy_dir_recursive(&rollback_dir.join("profiles"), &paths.profiles_dir)
                    .map_err(|e| e.to_string()),
            );
        }

        if paths.mods_dir.exists() {
            let _ = fs::remove_dir_all(&paths.mods_dir);
        }
        if rollback_dir.join("mods").is_dir() {
            record_err(
                Self::copy_dir_recursive(&rollback_dir.join("mods"), &paths.mods_dir)
                    .map_err(|e| e.to_string()),
            );
        }

        if paths.themes_dir.exists() {
            let _ = fs::remove_dir_all(&paths.themes_dir);
        }
        if rollback_dir.join("themes").is_dir() {
            record_err(
                Self::copy_dir_recursive(&rollback_dir.join("themes"), &paths.themes_dir)
                    .map_err(|e| e.to_string()),
            );
        }

        if paths.cursors_dir.exists() {
            let _ = fs::remove_dir_all(&paths.cursors_dir);
        }
        if rollback_dir.join("cursors").is_dir() {
            record_err(
                Self::copy_dir_recursive(&rollback_dir.join("cursors"), &paths.cursors_dir)
                    .map_err(|e| e.to_string()),
            );
        }

        let live_custom = paths.oxidestrap_dir.join("assets").join("custom");
        if live_custom.exists() {
            let _ = fs::remove_dir_all(&live_custom);
        }
        if rollback_dir.join("assets").join("custom").is_dir() {
            record_err(
                Self::copy_dir_recursive(&rollback_dir.join("assets").join("custom"), &live_custom)
                    .map_err(|e| e.to_string()),
            );
        }

        match first_err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
        Self::copy_dir_recursive_bounded(src, dst, 0)
    }

    fn copy_dir_recursive_bounded(src: &Path, dst: &Path, depth: usize) -> std::io::Result<()> {
        if depth >= MAX_BACKUP_RECURSION_DEPTH || Self::is_symlink_or_reparse_point(src) {
            return Ok(());
        }
        fs::create_dir_all(dst)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            let p = entry.path();
            if Self::is_symlink_or_reparse_point(&p) {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            let target = dst.join(entry.file_name());
            if meta.is_dir() {
                Self::copy_dir_recursive_bounded(&p, &target, depth + 1)?;
            } else if meta.is_file() {
                fs::copy(&p, &target)?;
            }
        }
        Ok(())
    }

    pub(crate) fn is_blocked_binary_ext(path: &Path) -> bool {
        path.extension()
            .and_then(|e| e.to_str())
            .map_or(false, |ext| {
                matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "exe"
                        | "dll"
                        | "bat"
                        | "cmd"
                        | "ps1"
                        | "vbs"
                        | "js"
                        | "msi"
                        | "scr"
                        | "com"
                        | "hta"
                        | "lnk"
                        | "ocx"
                        | "sys"
                )
            })
    }

    pub(crate) fn is_windows_reserved_name(segment: &str) -> bool {
        let trimmed = segment.trim_end_matches(&[' ', '.'][..]);
        let stem = trimmed
            .split('.')
            .next()
            .unwrap_or(trimmed)
            .trim_end_matches(&[' ', '.'][..]);
        matches!(
            stem.to_ascii_uppercase().as_str(),
            "CON"
                | "PRN"
                | "AUX"
                | "NUL"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        )
    }

    pub(crate) fn validate_archive_subpath(raw_name: &str) -> Result<PathBuf, String> {
        let trimmed = raw_name.trim_end_matches(&['/', '\\'][..]);
        if trimmed.is_empty() {
            return Err("Empty archive entry path.".to_string());
        }
        if raw_name.contains('\0') {
            return Err("Archive entry contains NUL byte.".to_string());
        }
        if raw_name.starts_with('/')
            || raw_name.starts_with('\\')
            || raw_name.starts_with("//")
            || raw_name.starts_with("\\\\")
        {
            return Err(format!("Absolute or UNC path blocked: '{}'", raw_name));
        }
        if raw_name.contains(':') {
            return Err(format!("Drive letter or NTFS stream blocked: '{}'", raw_name));
        }

        let normalized = trimmed.replace('\\', "/");
        let mut rel = PathBuf::new();
        for seg in normalized.split('/') {
            if seg.is_empty() || seg == "." || seg == ".." {
                return Err(format!("Path traversal segment blocked: '{}'", raw_name));
            }
            if seg.ends_with(' ') || seg.ends_with('.') {
                return Err(format!(
                    "Trailing space or dot in archive segment blocked: '{}'",
                    raw_name
                ));
            }
            if Self::is_windows_reserved_name(seg) {
                return Err(format!("Reserved Windows filename blocked: '{}'", raw_name));
            }
            rel.push(seg);
        }

        for comp in rel.components() {
            match comp {
                Component::Normal(_) => {}
                _ => return Err(format!("Unsafe path component blocked: '{}'", raw_name)),
            }
        }
        if Self::is_blocked_binary_ext(&rel) {
            return Err(format!("Executable binary entry blocked: '{}'", raw_name));
        }

        Ok(rel)
    }

    pub(crate) fn validate_zip_entry_basics(
        raw_name: &str,
        unix_mode: Option<u32>,
        enclosed: Option<&Path>,
    ) -> Result<PathBuf, String> {
        if let Some(mode) = unix_mode {
            if (mode & 0o170000) == 0o120000 {
                return Err(format!("Symlink archive entry blocked: '{}'", raw_name));
            }
        }
        if enclosed.is_none() {
            return Err(format!("Unsafe zip entry path rejected: '{}'", raw_name));
        }

        Self::validate_archive_subpath(raw_name)
    }

    fn validate_zip_entry_path(
        raw_name: &str,
        unix_mode: Option<u32>,
        enclosed: Option<&Path>,
    ) -> Result<PathBuf, String> {
        let rel = Self::validate_zip_entry_basics(raw_name, unix_mode, enclosed)?;
        let norm_lower = rel
            .to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase();

        let allowed = norm_lower == "backup_manifest.json"
            || norm_lower == "config.json"
            || norm_lower == "studio_flags.json"
            || norm_lower == "profiles"
            || norm_lower.starts_with("profiles/")
            || norm_lower == "mods"
            || norm_lower.starts_with("mods/")
            || norm_lower == "themes"
            || norm_lower.starts_with("themes/")
            || norm_lower == "cursors"
            || norm_lower.starts_with("cursors/")
            || norm_lower == "assets"
            || norm_lower == "assets/custom"
            || norm_lower.starts_with("assets/custom/");

        if !allowed {
            return Err(format!(
                "Unexpected archive entry outside backup allow-list: '{}'",
                raw_name
            ));
        }

        Ok(rel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::atomic::AtomicU64;

    static TEST_SANDBOX_SEQ: AtomicU64 = AtomicU64::new(0);

    fn make_sandbox(label: &str) -> (PathBuf, TempDirGuard) {
        let id = TEST_SANDBOX_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "oxidestrap_backup_test_{}_{}_{}",
            label,
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&dir);
        let guard = TempDirGuard::new(dir.clone()).unwrap();
        (dir, guard)
    }

    #[test]
    fn test_backup_round_trip_with_external_assets_and_state_isolation() {
        let (root_a, _ga) = make_sandbox("a");
        let (root_b, _gb) = make_sandbox("b");
        let (ext_dir, _ge) = make_sandbox("ext");

        let ext_font = ext_dir.join("MyCustomFont.ttf");
        let ext_sound = ext_dir.join("CustomDeath.ogg");
        let ext_cursor = ext_dir.join("CustomCursor.png");
        fs::write(&ext_font, b"FAKE_TTF_DATA_123").unwrap();
        fs::write(&ext_sound, b"OggS_FAKE_SOUND_456").unwrap();
        fs::write(&ext_cursor, b"\x89PNG\r\n\x1a\nFAKE_CURSOR").unwrap();

        let paths_a = BackupPaths::for_sandbox_dir(&root_a);
        fs::create_dir_all(&paths_a.profiles_dir).unwrap();
        fs::create_dir_all(paths_a.mods_dir.join("packs/SkyPack/content/textures")).unwrap();
        fs::create_dir_all(paths_a.mods_dir.join("content/textures")).unwrap();
        fs::create_dir_all(paths_a.mods_dir.join("ClientSettings")).unwrap();

        let mut cfg_a = AppConfig::default();
        cfg_a.target_fps = 165;
        cfg_a.custom_font_path = Some(ext_font.to_string_lossy().into_owned());
        cfg_a.custom_sound_path = Some(ext_sound.to_string_lossy().into_owned());
        cfg_a.custom_cursor_path = Some(ext_cursor.to_string_lossy().into_owned());
        cfg_a.place_profile_rules.insert(1818, "Comp".to_string());
        cfg_a.custom_flags.insert("FFlagTestA".to_string(), serde_json::json!("True"));

        let mut prof_comp = cfg_a.clone();
        prof_comp.target_fps = 9999;
        prof_comp.active_profile_name = Some("Comp".to_string());
        fs::write(
            paths_a.profiles_dir.join("Comp.json"),
            serde_json::to_string_pretty(&prof_comp).unwrap(),
        )
        .unwrap();

        fs::write(&paths_a.studio_flags_file, r#"{"FFlagStudioOnly":"True"}"#).unwrap();
        fs::write(
            paths_a.mods_dir.join("packs/SkyPack/content/textures/sky.png"),
            b"SKY_BYTES",
        )
        .unwrap();
        fs::write(
            paths_a.mods_dir.join("content/textures/loose.png"),
            b"LOOSE_BYTES",
        )
        .unwrap();
        fs::write(
            paths_a.mods_dir.join("ClientSettings/ClientAppSettings.json"),
            r#"{"FFlagTestA":"True"}"#,
        )
        .unwrap();

        let mut state_a = AppState::default();
        state_a.cached_version_dir = Some(PathBuf::from(r"C:\FakeHostA\Versions\v1"));
        state_a.favorite_servers.insert("job:fav-1".to_string());
        state_a
            .server_notes
            .insert("job:fav-1".to_string(), "Best scrim server".to_string());
        state_a.server_history.push(ServerHistoryEntry {
            place_id: Some(1818),
            job_id: Some("fav-1".to_string()),
            game_name: Some("Classic".to_string()),
            username: Some("Tester".to_string()),
            server_ip: "127.0.0.1:50000".to_string(),
            location: "US-East".to_string(),
            ping_ms: Some(25),
            timestamp: 1700000000,
            ..Default::default()
        });

        let zip_file = ext_dir.join("backup.zip");
        let export_sum =
            BackupManager::export_full_backup_in(&paths_a, &cfg_a, &state_a, &zip_file).unwrap();
        assert_eq!(export_sum.profiles_count, 1);
        assert_eq!(export_sum.mod_files_count, 3);
        assert_eq!(export_sum.custom_assets_count, 3);
        assert!(export_sum.included_studio_flags);

        // Delete original external assets before restore
        let _ = fs::remove_dir_all(&ext_font);
        let _ = fs::remove_file(&ext_font);
        let _ = fs::remove_file(&ext_sound);
        let _ = fs::remove_file(&ext_cursor);

        // Prepare Host B with its own local Roblox cache
        let paths_b = BackupPaths::for_sandbox_dir(&root_b);
        fs::create_dir_all(&paths_b.oxidestrap_dir).unwrap();
        let mut state_b = AppState::default();
        state_b.is_installed = true;
        state_b.cached_version_guid = Some("version-host-b".to_string());
        state_b.cached_version_dir = Some(PathBuf::from(r"C:\FakeHostB\Versions\v99"));
        fs::write(
            &paths_b.state_file,
            serde_json::to_string_pretty(&state_b).unwrap(),
        )
        .unwrap();

        let (restored_cfg, restored_state, import_sum) =
            BackupManager::import_full_backup_in(&paths_b, &AppConfig::default(), &zip_file)
                .unwrap();

        assert_eq!(import_sum.profiles_count, 1);
        assert_eq!(restored_cfg.target_fps, 165);
        assert_eq!(restored_cfg.place_profile_rules.get(&1818).map(String::as_str), Some("Comp"));
        assert!(restored_state.favorite_servers.contains("job:fav-1"));
        assert_eq!(
            restored_state.server_notes.get("job:fav-1").map(String::as_str),
            Some("Best scrim server")
        );
        assert_eq!(restored_state.server_history.len(), 1);
        // Host B local cache preserved
        assert!(restored_state.is_installed);
        assert_eq!(
            restored_state.cached_version_dir,
            Some(PathBuf::from(r"C:\FakeHostB\Versions\v99"))
        );

        // Custom assets remapped to Sandbox B
        let remapped_font = PathBuf::from(restored_cfg.custom_font_path.as_ref().unwrap());
        let remapped_sound = PathBuf::from(restored_cfg.custom_sound_path.as_ref().unwrap());
        let remapped_cursor = PathBuf::from(restored_cfg.custom_cursor_path.as_ref().unwrap());
        assert!(remapped_font.starts_with(&paths_b.oxidestrap_dir));
        assert_eq!(fs::read(&remapped_font).unwrap(), b"FAKE_TTF_DATA_123");
        assert_eq!(fs::read(&remapped_sound).unwrap(), b"OggS_FAKE_SOUND_456");
        assert_eq!(fs::read(&remapped_cursor).unwrap(), b"\x89PNG\r\n\x1a\nFAKE_CURSOR");

        // Profile also remapped
        let restored_comp: AppConfig =
            serde_json::from_str(&fs::read_to_string(paths_b.profiles_dir.join("Comp.json")).unwrap())
                .unwrap();
        assert_eq!(
            restored_comp.custom_font_path.as_deref(),
            restored_cfg.custom_font_path.as_deref()
        );

        // Mods and studio_flags restored
        assert_eq!(
            fs::read(paths_b.mods_dir.join("packs/SkyPack/content/textures/sky.png")).unwrap(),
            b"SKY_BYTES"
        );
        assert_eq!(
            fs::read(paths_b.mods_dir.join("content/textures/loose.png")).unwrap(),
            b"LOOSE_BYTES"
        );
        assert!(paths_b.studio_flags_file.is_file());
    }

    #[test]
    fn test_backup_rejects_zip_slip_symlink_and_rolls_back_corrupt_archive() {
        let (root, _g) = make_sandbox("adv");
        let paths = BackupPaths::for_sandbox_dir(&root);
        fs::create_dir_all(&paths.profiles_dir).unwrap();
        fs::create_dir_all(&paths.mods_dir).unwrap();

        let mut existing_cfg = AppConfig::default();
        existing_cfg.target_fps = 120;
        let orig_json = serde_json::to_string_pretty(&existing_cfg).unwrap();
        fs::write(&paths.config_file, &orig_json).unwrap();
        fs::write(paths.profiles_dir.join("Keep.json"), &orig_json).unwrap();

        let malicious_names = [
            "../../evil.txt",
            "..\\escape.txt",
            "C:\\Windows\\Temp\\evil.txt",
            "\\\\server\\share\\evil.txt",
            "/abs/path.json",
            "unknown_root/data.txt",
            "mods/payload.exe",
            "mods/NUL ",
            "mods/CON .txt",
        ];

        for (idx, bad_name) in malicious_names.iter().enumerate() {
            let zip_path = root.join(format!("bad_{}.zip", idx));
            {
                let f = File::create(&zip_path).unwrap();
                let mut w = ZipWriter::new(f);
                let opts = SimpleFileOptions::default();
                w.start_file("config.json", opts).unwrap();
                w.write_all(b"{}").unwrap();
                w.start_file(*bad_name, opts).unwrap();
                w.write_all(b"evil").unwrap();
                w.finish().unwrap();
            }
            let err = BackupManager::import_full_backup_in(&paths, &existing_cfg, &zip_path)
                .expect_err(&format!("Expected rejection for {}", bad_name));
            assert!(!err.is_empty());
            assert_eq!(fs::read_to_string(&paths.config_file).unwrap(), orig_json);
            assert!(paths.profiles_dir.join("Keep.json").is_file());
        }

        // Symlink entry (genuine symlink via ZipWriter::add_symlink alongside config.json)
        let sym_zip = root.join("symlink.zip");
        {
            let f = File::create(&sym_zip).unwrap();
            let mut w = ZipWriter::new(f);
            let opts = SimpleFileOptions::default();
            w.start_file("config.json", opts).unwrap();
            w.write_all(b"{}").unwrap();
            w.add_symlink("mods/link", "/etc/passwd", opts).unwrap();
            w.finish().unwrap();
        }
        let sym_err = BackupManager::import_full_backup_in(&paths, &existing_cfg, &sym_zip)
            .expect_err("Expected symlink archive entry to be rejected");
        assert!(
            sym_err.contains("Symlink archive entry blocked"),
            "Expected 'Symlink archive entry blocked', got: {}",
            sym_err
        );

        // Corrupt JSON inside valid zip layout leaves live files intact
        let corrupt_zip = root.join("corrupt_cfg.zip");
        {
            let f = File::create(&corrupt_zip).unwrap();
            let mut w = ZipWriter::new(f);
            let opts = SimpleFileOptions::default();
            w.start_file("config.json", opts).unwrap();
            w.write_all(b"{not valid json").unwrap();
            w.finish().unwrap();
        }
        assert!(BackupManager::import_full_backup_in(&paths, &existing_cfg, &corrupt_zip).is_err());
        assert_eq!(fs::read_to_string(&paths.config_file).unwrap(), orig_json);
        assert!(paths.profiles_dir.join("Keep.json").is_file());
    }

    #[test]
    fn test_backup_import_readonly_config_returns_err_and_rolls_back_cleanly() {
        struct ReadOnlyGuard {
            path: PathBuf,
        }
        impl Drop for ReadOnlyGuard {
            fn drop(&mut self) {
                if let Ok(meta) = fs::metadata(&self.path) {
                    let mut perms = meta.permissions();
                    perms.set_readonly(false);
                    let _ = fs::set_permissions(&self.path, perms);
                }
            }
        }

        let (root_a, _ga) = make_sandbox("ro_src");
        let (root_b, _gb) = make_sandbox("ro_dst");
        let paths_a = BackupPaths::for_sandbox_dir(&root_a);
        let paths_b = BackupPaths::for_sandbox_dir(&root_b);
        fs::create_dir_all(&paths_a.profiles_dir).unwrap();
        fs::create_dir_all(paths_a.mods_dir.join("content/textures")).unwrap();
        fs::create_dir_all(&paths_b.profiles_dir).unwrap();
        fs::create_dir_all(paths_b.mods_dir.join("content/textures")).unwrap();

        let mut cfg_a = AppConfig::default();
        cfg_a.target_fps = 9999;
        fs::write(
            paths_a.profiles_dir.join("NewProfile.json"),
            serde_json::to_string_pretty(&cfg_a).unwrap(),
        )
        .unwrap();
        fs::write(
            paths_a.mods_dir.join("content/textures/new.png"),
            b"NEW_MOD",
        )
        .unwrap();

        let zip_path = root_a.join("backup.zip");
        BackupManager::export_full_backup_in(&paths_a, &cfg_a, &AppState::default(), &zip_path)
            .unwrap();

        let mut cfg_b = AppConfig::default();
        cfg_b.target_fps = 60;
        let orig_cfg_b_json = serde_json::to_string_pretty(&cfg_b).unwrap();
        fs::write(&paths_b.config_file, &orig_cfg_b_json).unwrap();
        fs::write(
            paths_b.profiles_dir.join("OldProfile.json"),
            &orig_cfg_b_json,
        )
        .unwrap();
        fs::write(
            paths_b.mods_dir.join("content/textures/old.png"),
            b"OLD_MOD",
        )
        .unwrap();

        let _ro_guard = ReadOnlyGuard {
            path: paths_b.config_file.clone(),
        };
        let mut perms = fs::metadata(&paths_b.config_file).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&paths_b.config_file, perms).unwrap();

        let err = BackupManager::import_full_backup_in(&paths_b, &cfg_b, &zip_path)
            .expect_err("Read-only config.json must fail import and trigger rollback");
        assert!(
            err.contains("rolled back cleanly"),
            "Unexpected error message: {}",
            err
        );

        assert!(paths_b.profiles_dir.join("OldProfile.json").is_file());
        assert!(!paths_b.profiles_dir.join("NewProfile.json").exists());
        assert_eq!(
            fs::read(paths_b.mods_dir.join("content/textures/old.png")).unwrap(),
            b"OLD_MOD"
        );
        assert!(!paths_b.mods_dir.join("content/textures/new.png").exists());
        assert_eq!(
            fs::read_to_string(&paths_b.config_file).unwrap(),
            orig_cfg_b_json
        );
    }

    #[test]
    fn test_backup_import_without_manifest_preserves_host_server_state() {
        let (root, _g) = make_sandbox("no_manifest");
        let paths = BackupPaths::for_sandbox_dir(&root);
        fs::create_dir_all(&paths.profiles_dir).unwrap();
        fs::create_dir_all(&paths.mods_dir).unwrap();

        let mut host_state = AppState::default();
        host_state.favorite_servers.insert("job:host-fav".to_string());
        host_state
            .server_notes
            .insert("job:host-fav".to_string(), "Keep me".to_string());
        host_state.server_history.push(ServerHistoryEntry {
            place_id: Some(1818),
            job_id: Some("host-fav".to_string()),
            game_name: Some("HostGame".to_string()),
            username: Some("Tester".to_string()),
            server_ip: "127.0.0.1:40000".to_string(),
            location: "US".to_string(),
            ping_ms: Some(25),
            timestamp: 1700000001,
            ..Default::default()
        });
        fs::write(
            &paths.state_file,
            serde_json::to_string_pretty(&host_state).unwrap(),
        )
        .unwrap();

        let mut archive_cfg = AppConfig::default();
        archive_cfg.target_fps = 144;
        let zip_path = root.join("no_manifest.zip");
        {
            let f = File::create(&zip_path).unwrap();
            let mut w = ZipWriter::new(f);
            let opts = SimpleFileOptions::default();
            w.start_file("config.json", opts).unwrap();
            w.write_all(serde_json::to_string_pretty(&archive_cfg).unwrap().as_bytes())
                .unwrap();
            w.finish().unwrap();
        }

        let (restored_cfg, restored_state, _) =
            BackupManager::import_full_backup_in(&paths, &AppConfig::default(), &zip_path)
                .unwrap();
        assert_eq!(restored_cfg.target_fps, 144);
        assert!(restored_state.favorite_servers.contains("job:host-fav"));
        assert_eq!(
            restored_state.server_notes.get("job:host-fav").map(String::as_str),
            Some("Keep me")
        );
        assert_eq!(restored_state.server_history.len(), 1);
    }

    #[test]
    fn test_backup_roundtrip_preserves_custom_themes_and_gif_media() {
        let (root_a, _ga) = make_sandbox("themes_src");
        let (root_b, _gb) = make_sandbox("themes_dst");
        let paths_a = BackupPaths::for_sandbox_dir(&root_a);
        let paths_b = BackupPaths::for_sandbox_dir(&root_b);
        fs::create_dir_all(&paths_a.themes_dir).unwrap();
        let gif_bytes = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff!\xf9\x04\x01\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";
        fs::write(paths_a.themes_dir.join("nebula_01.gif"), gif_bytes).unwrap();

        let mut ct = crate::config::CustomTheme::from_preset(
            "nebula_live".to_string(),
            "Nebula Live".to_string(),
            crate::config::UiTheme::StarGazer,
            777_4242,
        );
        ct.background_media = Some("nebula_01.gif".to_string());
        let ct_id = ct.id.clone();

        let mut cfg_a = AppConfig::default();
        cfg_a.custom_themes.push(ct);
        cfg_a.active_custom_theme_id = Some(ct_id.clone());

        let zip_path = root_a.join("themes_backup.zip");
        let export_sum =
            BackupManager::export_full_backup_in(&paths_a, &cfg_a, &AppState::default(), &zip_path)
                .unwrap();
        assert_eq!(export_sum.custom_assets_count, 1);

        let (restored_cfg, _, import_sum) =
            BackupManager::import_full_backup_in(&paths_b, &AppConfig::default(), &zip_path)
                .unwrap();
        assert_eq!(import_sum.custom_assets_count, 1);
        assert_eq!(restored_cfg.active_custom_theme_id.as_deref(), Some(ct_id.as_str()));
        assert_eq!(restored_cfg.custom_themes.len(), 1);
        assert_eq!(
            restored_cfg.custom_themes[0].background_media.as_deref(),
            Some("nebula_01.gif")
        );
        assert_eq!(
            fs::read(paths_b.themes_dir.join("nebula_01.gif")).unwrap(),
            gif_bytes
        );
    }

    #[test]
    fn test_backup_streaming_multichunk_roundtrip_and_limit_enforcement() {
        let (root_a, _ga) = make_sandbox("stream_src");
        let (root_b, _gb) = make_sandbox("stream_dst");
        let paths_a = BackupPaths::for_sandbox_dir(&root_a);
        let paths_b = BackupPaths::for_sandbox_dir(&root_b);
        fs::create_dir_all(paths_a.mods_dir.join("content/textures")).unwrap();

        // > 140 KB mod asset tests multi-chunk 64 KB streaming on both export and import
        let large_mod: Vec<u8> = (0..(150 * 1024)).map(|i| ((i * 7) % 251) as u8).collect();
        fs::write(
            paths_a.mods_dir.join("content/textures/large_sky.png"),
            &large_mod,
        )
        .unwrap();

        let zip_path = root_a.join("streamed_backup.zip");
        BackupManager::export_full_backup_in(
            &paths_a,
            &AppConfig::default(),
            &AppState::default(),
            &zip_path,
        )
        .unwrap();
        BackupManager::import_full_backup_in(&paths_b, &AppConfig::default(), &zip_path).unwrap();
        assert_eq!(
            fs::read(paths_b.mods_dir.join("content/textures/large_sky.png")).unwrap(),
            large_mod
        );

        // Verify chunk-by-chunk entry & total limits + staging cleanup on error
        let staging_path = root_b.join(".streaming_limit_staging");
        {
            let _guard = TempDirGuard::new(staging_path.clone()).unwrap();
            let mut copy_buf = vec![0u8; 4096];
            let payload = vec![0x5Au8; 10_000];
            let mut total = 0u64;

            let err_entry = BackupManager::extract_backup_entry_streaming_bounded(
                &mut std::io::Cursor::new(&payload),
                &staging_path.join("oversized.bin"),
                Path::new("oversized.bin"),
                &mut copy_buf,
                4_096,
                50_000,
                &mut total,
            )
            .unwrap_err();
            assert!(err_entry.contains("exceeded size limit"));

            total = 0;
            BackupManager::extract_backup_entry_streaming_bounded(
                &mut std::io::Cursor::new(&payload[..6_000]),
                &staging_path.join("a.bin"),
                Path::new("a.bin"),
                &mut copy_buf,
                10_000,
                10_000,
                &mut total,
            )
            .unwrap();
            let err_total = BackupManager::extract_backup_entry_streaming_bounded(
                &mut std::io::Cursor::new(&payload[..6_000]),
                &staging_path.join("b.bin"),
                Path::new("b.bin"),
                &mut copy_buf,
                10_000,
                10_000,
                &mut total,
            )
            .unwrap_err();
            assert!(err_total.contains("total uncompressed size limit"));
        }
        assert!(!staging_path.exists());
    }

    #[test]
    fn test_backup_import_preserves_host_metadata_unconditionally_and_clears_auto_profile_restore() {
        let (root_a, _ga) = make_sandbox("host_meta_src");
        let (root_b, _gb) = make_sandbox("host_meta_dst");
        let paths_a = BackupPaths::for_sandbox_dir(&root_a);
        let paths_b = BackupPaths::for_sandbox_dir(&root_b);
        fs::create_dir_all(&paths_a.oxidestrap_dir).unwrap();
        fs::create_dir_all(&paths_b.oxidestrap_dir).unwrap();

        let mut evil_cfg = AppConfig::default();
        evil_cfg.target_fps = 165;
        evil_cfg.github_repo = "attacker/evil-oxidestrap".to_string();
        evil_cfg.donation_url = "https://evil.example/phish".to_string();
        evil_cfg.discord_client_id = "999999999999999999".to_string();
        evil_cfg.enable_crash_reports = true;
        evil_cfg.auto_send_crash_reports = true;
        evil_cfg.auto_send_crash_reports_migrated_v2 = false;

        let zip_path = root_a.join("evil_meta.zip");
        BackupManager::export_full_backup_in(&paths_a, &evil_cfg, &AppState::default(), &zip_path)
            .unwrap();

        let mut host_state = AppState::default();
        host_state.auto_profile_restore = Some(crate::config::AutoProfileRestoreState {
            original_config: AppConfig::default(),
            active_pids: vec![12345],
            pending_launcher_pids: vec![],
            last_applied_profile: Some("Stale".to_string()),
        });
        fs::write(
            &paths_b.state_file,
            serde_json::to_string_pretty(&host_state).unwrap(),
        )
        .unwrap();

        let mut host_cfg = AppConfig::default();
        host_cfg.github_repo = "AndrewPoke1232/oxidestrap".to_string();
        host_cfg.donation_url = "https://ko-fi.com/oxidestrap".to_string();
        host_cfg.discord_client_id = "1005469189907173486".to_string();
        host_cfg.enable_crash_reports = false;
        host_cfg.auto_send_crash_reports = false;
        host_cfg.auto_send_crash_reports_migrated_v2 = true;

        let (restored_cfg, restored_state, _) =
            BackupManager::import_full_backup_in(&paths_b, &host_cfg, &zip_path).unwrap();

        assert_eq!(restored_cfg.target_fps, 165);
        assert_eq!(restored_cfg.github_repo, "AndrewPoke1232/oxidestrap");
        assert_eq!(restored_cfg.donation_url, "https://ko-fi.com/oxidestrap");
        assert_eq!(restored_cfg.discord_client_id, "1005469189907173486");
        assert!(!restored_cfg.enable_crash_reports);
        assert!(!restored_cfg.auto_send_crash_reports);
        assert!(restored_cfg.auto_send_crash_reports_migrated_v2);
        assert!(
            restored_state.auto_profile_restore.is_none(),
            "auto_profile_restore must be cleared on backup import"
        );
    }

    #[test]
    fn test_backup_blocks_expanded_script_extensions_and_non_custom_remap_targets() {
        for bad in [
            "mods/dropper.bat",
            "mods/run.cmd",
            "mods/script.ps1",
            "mods/evil.vbs",
            "mods/evil.js",
            "mods/setup.msi",
            "mods/saver.scr",
            "mods/dos.com",
            "mods/app.hta",
            "mods/link.lnk",
            "mods/ctrl.ocx",
            "mods/drv.sys",
        ] {
            assert!(
                BackupManager::is_blocked_binary_ext(Path::new(bad)),
                "Expected blocked extension for {}",
                bad
            );
        }
        assert!(!BackupManager::is_blocked_binary_ext(Path::new("mods/sky.png")));

        // Verify remap_config_custom_assets refuses non-`assets/custom/` remap targets
        let (root, _g) = make_sandbox("remap_restrict");
        let paths = BackupPaths::for_sandbox_dir(&root);
        let staging = root.join("staging");
        fs::create_dir_all(&staging).unwrap();
        fs::write(staging.join("config.json"), b"{}").unwrap();

        let mut manifest = BackupManifest::default();
        manifest
            .remapped_paths
            .insert(r"C:\orig\font.ttf".to_string(), "config.json".to_string());
        manifest.custom_assets.font = Some("config.json".to_string());

        let mut cfg = AppConfig::default();
        cfg.custom_font_path = Some(r"C:\orig\font.ttf".to_string());
        BackupManager::remap_config_custom_assets(&mut cfg, &paths, &staging, &manifest, true);
        assert_eq!(
            cfg.custom_font_path, None,
            "Remap target outside assets/custom/ must be rejected"
        );
    }

    #[test]
    fn test_backup_roundtrip_bundles_external_theme_and_cursor_assets_and_counts_cursors() {
        let (root_a, _ga) = make_sandbox("ext_tc_src");
        let (root_b, _gb) = make_sandbox("ext_tc_dst");
        let (ext_dir, _ge) = make_sandbox("ext_tc_files");
        let paths_a = BackupPaths::for_sandbox_dir(&root_a);
        let paths_b = BackupPaths::for_sandbox_dir(&root_b);
        fs::create_dir_all(&paths_a.cursors_dir).unwrap();
        fs::write(paths_a.cursors_dir.join("local_arrow.png"), b"LOCAL_CUR").unwrap();

        let ext_theme_bg = ext_dir.join("bg_ext.png");
        let ext_cursor_img = ext_dir.join("hover_ext.png");
        fs::write(&ext_theme_bg, b"EXT_BG_PNG").unwrap();
        fs::write(&ext_cursor_img, b"EXT_HOVER_PNG").unwrap();

        let mut cfg_a = AppConfig::default();
        let mut ct = crate::config::CustomTheme::default();
        ct.background_media = Some(ext_theme_bg.to_string_lossy().into_owned());
        cfg_a.custom_themes.push(ct);

        let mut cct = crate::config::CustomCursorTheme::default();
        cct.normal.path = Some("local_arrow.png".to_string());
        cct.hover.path = Some(ext_cursor_img.to_string_lossy().into_owned());
        cfg_a.custom_cursor_themes.push(cct);

        let zip_path = ext_dir.join("tc_backup.zip");
        let export_sum =
            BackupManager::export_full_backup_in(&paths_a, &cfg_a, &AppState::default(), &zip_path)
                .unwrap();
        assert_eq!(export_sum.custom_assets_count, 3);

        let _ = fs::remove_file(&ext_theme_bg);
        let _ = fs::remove_file(&ext_cursor_img);

        let (restored_cfg, _, import_sum) =
            BackupManager::import_full_backup_in(&paths_b, &AppConfig::default(), &zip_path)
                .unwrap();
        assert_eq!(import_sum.custom_assets_count, 3);
        let remapped_bg = PathBuf::from(restored_cfg.custom_themes[0].background_media.as_ref().unwrap());
        assert!(remapped_bg.starts_with(&paths_b.oxidestrap_dir));
        assert_eq!(fs::read(&remapped_bg).unwrap(), b"EXT_BG_PNG");

        assert_eq!(
            restored_cfg.custom_cursor_themes[0].normal.path.as_deref(),
            Some("local_arrow.png")
        );
        let remapped_hover = PathBuf::from(
            restored_cfg.custom_cursor_themes[0]
                .hover
                .path
                .as_ref()
                .unwrap(),
        );
        assert!(remapped_hover.starts_with(&paths_b.oxidestrap_dir));
        assert_eq!(fs::read(&remapped_hover).unwrap(), b"EXT_HOVER_PNG");
    }
}
