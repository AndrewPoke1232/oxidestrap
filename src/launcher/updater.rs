use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Cursor, Read, Seek, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use serde::Deserialize;
use zip::ZipArchive;
use crate::config::{AppState, Paths};

const PKG_STREAM_BUF_SIZE: usize = 64 * 1024;
const PKG_SMALL_INMEM_LIMIT: usize = 2 * 1024 * 1024;
const MAX_SELF_UPDATE_BYTES: u64 = 64 * 1024 * 1024;

struct TempFileGuard {
    path: PathBuf,
    active: bool,
}

impl TempFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, active: true }
    }

    fn disarm(&mut self) {
        self.active = false;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn copy_stream_with_buf<R: Read, W: Write>(
    reader: &mut R,
    writer: &mut W,
    buf: &mut [u8],
) -> io::Result<u64> {
    let mut total = 0u64;
    loop {
        let n = match reader.read(buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(ref e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        writer.write_all(&buf[..n])?;
        total = total.saturating_add(n as u64);
    }
    Ok(total)
}

fn extract_zip_archive_streaming<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    extract_root: &std::path::Path,
    buf: &mut [u8],
) -> Result<(), String> {
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| e.to_string())?;
        let rel_name = match file.enclosed_name() {
            Some(path) => path.to_path_buf(),
            None => continue,
        };

        let outpath = extract_root.join(rel_name);

        if file.is_dir() {
            fs::create_dir_all(&outpath).map_err(|e| e.to_string())?;
        } else {
            if let Some(p) = outpath.parent() {
                if !p.exists() {
                    let _ = fs::create_dir_all(p);
                }
            }
            let out_file = File::create(&outpath).map_err(|e| e.to_string())?;
            let mut writer = BufWriter::with_capacity(PKG_STREAM_BUF_SIZE, out_file);
            copy_stream_with_buf(&mut file, &mut writer, buf).map_err(|e| e.to_string())?;
            writer.flush().map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Streams a downloaded Roblox/Studio package ZIP to disk (with a fast <= 2 MB in-memory path
/// for small packages so total RAM across 4 workers stays strictly <= 8 MB), then extracts it
/// via a reusable 64 KB buffer. Always deletes any temp zip via `TempFileGuard`.
fn stream_download_and_extract_zip<R: Read>(
    mut reader: R,
    content_length: Option<u64>,
    pkg_name: &str,
    pkg_idx: usize,
    target_dir: &std::path::Path,
    extract_root: &std::path::Path,
    buf: &mut [u8],
) -> Result<(), String> {
    let tmp_path = target_dir.join(format!(".pkg_tmp_{}_{}.zip", std::process::id(), pkg_idx));
    let mut tmp_guard: Option<TempFileGuard> = None;

    if let Some(cl) = content_length.filter(|&n| n <= PKG_SMALL_INMEM_LIMIT as u64) {
        let mut mem = Vec::with_capacity(cl as usize);
        let mut spilled_writer: Option<BufWriter<File>> = None;

        loop {
            let n = match reader.read(buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(ref e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(format!("Failed to read {}: {}", pkg_name, e)),
            };
            if let Some(ref mut w) = spilled_writer {
                w.write_all(&buf[..n])
                    .map_err(|e| format!("Failed to stage {}: {}", pkg_name, e))?;
            } else if mem.len().saturating_add(n) <= PKG_SMALL_INMEM_LIMIT {
                mem.extend_from_slice(&buf[..n]);
            } else {
                // Server exceeded small-package threshold; spill cleanly to Drop-guarded temp zip
                let guard = TempFileGuard::new(tmp_path.clone());
                let file = File::create(&guard.path)
                    .map_err(|e| format!("Failed to create temp zip for {}: {}", pkg_name, e))?;
                let mut w = BufWriter::with_capacity(PKG_STREAM_BUF_SIZE, file);
                w.write_all(&mem)
                    .map_err(|e| format!("Failed to stage {}: {}", pkg_name, e))?;
                mem = Vec::new();
                w.write_all(&buf[..n])
                    .map_err(|e| format!("Failed to stage {}: {}", pkg_name, e))?;
                tmp_guard = Some(guard);
                spilled_writer = Some(w);
            }
        }

        if let Some(mut w) = spilled_writer {
            w.flush()
                .map_err(|e| format!("Failed to flush temp zip for {}: {}", pkg_name, e))?;
            drop(w);
        } else {
            let mut archive = ZipArchive::new(Cursor::new(mem))
                .map_err(|e| format!("Zip error in {}: {}", pkg_name, e))?;
            return extract_zip_archive_streaming(&mut archive, extract_root, buf);
        }
    } else {
        let guard = TempFileGuard::new(tmp_path);
        {
            let file = File::create(&guard.path)
                .map_err(|e| format!("Failed to create temp zip for {}: {}", pkg_name, e))?;
            let mut writer = BufWriter::with_capacity(PKG_STREAM_BUF_SIZE, file);
            copy_stream_with_buf(&mut reader, &mut writer, buf)
                .map_err(|e| format!("Failed to read {}: {}", pkg_name, e))?;
            writer
                .flush()
                .map_err(|e| format!("Failed to flush temp zip for {}: {}", pkg_name, e))?;
        }
        tmp_guard = Some(guard);
    }

    // Scope archive & file handle so Windows file handle closes BEFORE TempFileGuard drops.
    if let Some(ref guard) = tmp_guard {
        let file = File::open(&guard.path)
            .map_err(|e| format!("Failed to open staged zip {}: {}", pkg_name, e))?;
        let mut archive = ZipArchive::new(BufReader::with_capacity(PKG_STREAM_BUF_SIZE, file))
            .map_err(|e| format!("Zip error in {}: {}", pkg_name, e))?;
        extract_zip_archive_streaming(&mut archive, extract_root, buf)?;
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
pub struct ClientVersionResponse {
    pub version: String,
    #[serde(rename = "clientVersionUpload")]
    pub client_version_upload: String,
    pub bootstrapper_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub struct RobloxStudioInfo {
    pub version_dir: PathBuf,
    pub exe_path: PathBuf,
    pub version_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayerRollbackOutcome {
    SwitchedLocal {
        rolled_back_to: String,
        version_dir: PathBuf,
        superseded_version: Option<String>,
    },
    NeedsDownload {
        target_version: String,
    },
}

/// Parses an executable path from a shell command string (e.g., `"C:\path\to\exe" %1` or `C:\path\to\exe args`).
#[allow(dead_code)]
pub fn extract_exe_from_command(cmd: &str) -> Option<PathBuf> {
    let trimmed = cmd.trim();
    if trimmed.starts_with('"') {
        if let Some(end_quote) = trimmed[1..].find('"') {
            let path_str = &trimmed[1..1 + end_quote];
            let p = PathBuf::from(path_str);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    if let Some(first_token) = trimmed.split_whitespace().next() {
        let p = PathBuf::from(first_token.trim_matches('"'));
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

#[cfg(windows)]
#[allow(dead_code)]
pub fn query_hkcu_string(subkey: &str, value_name: Option<&str>) -> Option<String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
        REG_EXPAND_SZ, REG_SZ,
    };

    let sub_key_w: Vec<u16> = OsStr::new(subkey)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub_key_w.as_ptr(), 0, KEY_READ, &mut hkey) == 0 {
            let val_name_w: Option<Vec<u16>> = value_name.map(|v| {
                OsStr::new(v)
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect()
            });
            let val_ptr = val_name_w.as_ref().map(|v| v.as_ptr()).unwrap_or(std::ptr::null());

            let mut buf = [0u16; 1024];
            let mut size = (buf.len() * 2) as u32;
            let mut val_type = 0u32;

            let status = RegQueryValueExW(
                hkey,
                val_ptr,
                std::ptr::null_mut(),
                &mut val_type,
                buf.as_mut_ptr() as *mut u8,
                &mut size,
            );
            RegCloseKey(hkey);

            if status == 0 && (val_type == REG_SZ || val_type == REG_EXPAND_SZ) {
                let len = (size as usize / 2).saturating_sub(1);
                let s = String::from_utf16_lossy(&buf[..len]);
                let trimmed = s.trim_matches('\0').trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
    }
    None
}

#[cfg(not(windows))]
pub fn query_hkcu_string(_subkey: &str, _value_name: Option<&str>) -> Option<String> {
    None
}

pub struct RobloxUpdater;

/// Represents an installed local Roblox Player (`RobloxPlayerBeta.exe`) build.
/// Strictly excludes Roblox Studio installations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledPlayerVersion {
    pub version_guid: String,
    pub path: PathBuf,
    pub modified_secs: u64,
    pub installed_secs: u64,
    pub is_latest_cached: bool,
}

impl InstalledPlayerVersion {
    /// Returns the local installation timestamp formatted as YYYY-MM-DD HH:MM, or "Unknown" if 0.
    pub fn formatted_install_date(&self) -> String {
        let secs = if self.installed_secs > 0 {
            self.installed_secs
        } else {
            self.modified_secs
        };
        if secs == 0 {
            return "Unknown".to_string();
        }
        let st = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
        let dt: chrono::DateTime<chrono::Local> = st.into();
        dt.format("%Y-%m-%d %H:%M").to_string()
    }
}

impl RobloxUpdater {
    pub const API_URL: &'static str = "https://clientsettings.roblox.com/v2/client-version/WindowsPlayer";
    pub const CDN_BASE: &'static str = "https://setup.rbxcdn.com";

    /// Normalizes a deployment channel slug (`"LIVE"` by default; strips whitespace/unsafe chars).
    pub fn normalize_channel_name(raw: &str) -> String {
        let cleaned: String = raw
            .trim()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        if cleaned.is_empty() || cleaned.eq_ignore_ascii_case("live") {
            "LIVE".to_string()
        } else {
            cleaned
        }
    }

    pub fn version_api_url_for_channel(channel: &str) -> String {
        let norm = Self::normalize_channel_name(channel);
        if norm.eq_ignore_ascii_case("LIVE") {
            Self::API_URL.to_string()
        } else {
            format!("{}/channel/{}", Self::API_URL, norm)
        }
    }

    pub fn cdn_base_for_channel(channel: &str) -> String {
        let norm = Self::normalize_channel_name(channel);
        if norm.eq_ignore_ascii_case("LIVE") {
            Self::CDN_BASE.to_string()
        } else {
            format!("{}/channel/{}", Self::CDN_BASE, norm.to_ascii_lowercase())
        }
    }

    /// Standard packages that make up the Windows Roblox Client
    pub const PACKAGES: &'static [&'static str] = &[
        "RobloxApp.zip",
        "shaders.zip",
        "ssl.zip",
        "WebView2.zip",
        "content-textures2.zip",
        "content-terrain.zip",
        "content-platform-fonts.zip",
        "content-sounds.zip",
        "content-avatar.zip",
    ];

    /// Ensures that AppSettings.xml exists and is valid in the specified version directory.
    /// Ensures valid AppSettings.xml exists in the Roblox/Studio version directory.
    /// Without a valid AppSettings.xml (e.g. if missing or 0 bytes), RobloxPlayerBeta.exe cannot locate content directories and immediately exits with error code 1.
    pub fn ensure_app_settings_xml(version_dir: &std::path::Path) -> std::io::Result<()> {
        static VALIDATED_DIRS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<PathBuf>>> =
            std::sync::OnceLock::new();
        let app_settings = version_dir.join("AppSettings.xml");
        let meta = fs::metadata(&app_settings);

        if let Ok(ref m) = meta {
            if m.len() >= 60 {
                let cache = VALIDATED_DIRS.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()));
                if let Ok(guard) = cache.lock() {
                    if guard.contains(version_dir) {
                        return Ok(());
                    }
                }
            }
        }

        let needs_write = match meta {
            Ok(m) if m.len() > 0 => {
                if let Ok(content) = fs::read_to_string(&app_settings) {
                    !content.contains("<ContentFolder>") || !content.contains("<BaseUrl>")
                } else {
                    true
                }
            }
            _ => true,
        };

        if needs_write {
            let xml = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<Settings>\r\n\t<ContentFolder>content</ContentFolder>\r\n\t<BaseUrl>http://www.roblox.com</BaseUrl>\r\n</Settings>\r\n";
            fs::write(&app_settings, xml)?;
        }

        let cache = VALIDATED_DIRS.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()));
        if let Ok(mut guard) = cache.lock() {
            guard.insert(version_dir.to_path_buf());
        }
        Ok(())
    }

    #[inline]
    fn dir_mtime_ms(path: &std::path::Path) -> Option<u64> {
        fs::metadata(path)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
    }

    /// Maps Roblox Player or Studio package zip file to its relative subdirectory inside the version folder
    pub fn package_destination(pkg_name: &str) -> &'static str {
        if pkg_name.starts_with("ApplicationConfig") {
            "ApplicationConfig"
        } else if pkg_name.starts_with("BuiltInStandalonePlugins") {
            "BuiltInStandalonePlugins"
        } else if pkg_name.starts_with("BuiltInPlugins") {
            "BuiltInPlugins"
        } else if pkg_name.starts_with("Plugins") {
            "Plugins"
        } else if pkg_name.starts_with("StudioFonts") {
            "StudioFonts"
        } else if pkg_name.starts_with("WebView2RuntimeInstaller") {
            "WebView2RuntimeInstaller"
        } else if pkg_name.starts_with("studiocontent-models") {
            "StudioContent/models"
        } else if pkg_name.starts_with("studiocontent-textures") {
            "StudioContent/textures"
        } else if pkg_name.starts_with("content-qt_translations") {
            "content/qt_translations"
        } else if pkg_name.starts_with("content-studio_svg_textures") {
            "content/studio_svg_textures"
        } else if pkg_name.starts_with("content-api-docs") || pkg_name.starts_with("content-api_docs") {
            "content/api_docs"
        } else if pkg_name.starts_with("content-avatar") {
            "content/avatar"
        } else if pkg_name.starts_with("content-configs") {
            "content/configs"
        } else if pkg_name.starts_with("content-fonts") {
            "content/fonts"
        } else if pkg_name.starts_with("content-sky") {
            "content/sky"
        } else if pkg_name.starts_with("content-sounds") {
            "content/sounds"
        } else if pkg_name.starts_with("content-models") {
            "content/models"
        } else if pkg_name.starts_with("content-textures2") || pkg_name == "content-textures.zip" {
            "content/textures"
        } else if pkg_name.starts_with("content-textures3") {
            "PlatformContent/pc/textures"
        } else if pkg_name.starts_with("content-terrain") {
            "PlatformContent/pc/terrain"
        } else if pkg_name.starts_with("content-platform-fonts") {
            "PlatformContent/pc/fonts"
        } else if pkg_name.starts_with("content-platform-dictionaries") {
            "PlatformContent/pc/shared_compression_dictionaries"
        } else if pkg_name.starts_with("extracontent-luapackages") {
            "ExtraContent/LuaPackages"
        } else if pkg_name.starts_with("extracontent-translations") {
            "ExtraContent/translations"
        } else if pkg_name.starts_with("extracontent-models") {
            "ExtraContent/models"
        } else if pkg_name.starts_with("extracontent-textures") {
            "ExtraContent/textures"
        } else if pkg_name.starts_with("extracontent-places") {
            "ExtraContent/places"
        } else if pkg_name.starts_with("extracontent-scripts") {
            "ExtraContent/scripts"
        } else if pkg_name.starts_with("shaders") {
            "shaders"
        } else if pkg_name.starts_with("ssl") {
            "ssl"
        } else {
            "" // Target root for RobloxApp.zip, RobloxStudio.zip, Libraries.zip, LibrariesQt5.zip, WebView2.zip, redist.zip, etc.
        }
    }

    /// Queries Roblox CDN manifest for all required package names for the version
    #[allow(dead_code)]
    pub fn fetch_package_list(version_hash: &str) -> Vec<String> {
        Self::fetch_package_list_for_channel(version_hash, "LIVE")
    }

    pub fn fetch_package_list_for_channel(version_hash: &str, channel: &str) -> Vec<String> {
        let cdn_primary = Self::cdn_base_for_channel(channel);
        let candidates = if cdn_primary == Self::CDN_BASE {
            vec![Self::CDN_BASE.to_string()]
        } else {
            vec![cdn_primary, Self::CDN_BASE.to_string()]
        };
        let agent = crate::fastflags::catalog::DynamicFlagAggregator::create_agent()
            .unwrap_or_else(|_| ureq::agent());
        for base in candidates {
            let manifest_url = format!("{}/{}-rbxPkgManifest.txt", base, version_hash);
            if let Ok(resp) = agent
                .get(&manifest_url)
                .timeout(std::time::Duration::from_secs(6))
                .call()
            {
                if let Ok(text) = resp.into_string() {
                    let mut pkgs = Vec::new();
                    for line in text.lines() {
                        let trimmed = line.trim();
                        if trimmed.ends_with(".zip") {
                            pkgs.push(trimmed.to_string());
                        }
                    }
                    if !pkgs.is_empty() {
                        return pkgs;
                    }
                }
            }
        }
        Self::PACKAGES.iter().map(|s| s.to_string()).collect()
    }

    /// Queries Roblox CDN for current client version
    pub fn fetch_latest_version() -> Result<ClientVersionResponse, String> {
        let cfg = crate::config::AppConfig::load();
        Self::fetch_latest_version_for_channel(&cfg.roblox_channel)
    }

    pub fn fetch_latest_version_for_channel(channel: &str) -> Result<ClientVersionResponse, String> {
        Self::fetch_latest_version_for_channel_with_timeout(
            channel,
            std::time::Duration::from_secs(8),
        )
    }

    pub fn fetch_latest_version_for_channel_with_timeout(
        channel: &str,
        timeout: std::time::Duration,
    ) -> Result<ClientVersionResponse, String> {
        let url = Self::version_api_url_for_channel(channel);
        let agent = crate::fastflags::catalog::DynamicFlagAggregator::create_agent()
            .unwrap_or_else(|_| ureq::agent());
        let resp = agent
            .get(&url)
            .set("User-Agent", "OxideStrap/1.0 (Windows NT 10.0; Win64; x64; RobloxBootstrapper)")
            .timeout(timeout)
            .call()
            .map_err(|e| format!("Network request failed ({}): {}", url, e))?;

        let parsed: ClientVersionResponse = resp
            .into_json()
            .map_err(|e| format!("Failed to parse version JSON: {}", e))?;

        Ok(parsed)
    }

    /// Returns all local directories containing a valid `RobloxPlayerBeta.exe` installation
    pub fn get_all_installed_version_dirs() -> Vec<PathBuf> {
        let mut candidate_dirs = vec![Paths::roblox_versions_dir()];
        if !Paths::has_test_roblox_versions_dir() {
            candidate_dirs.push(Paths::bloxstrap_versions_dir());
            if let Ok(pf86) = std::env::var("ProgramFiles(x86)") {
                candidate_dirs.push(PathBuf::from(pf86).join("Roblox").join("Versions"));
            }
            if let Ok(pf) = std::env::var("ProgramFiles") {
                candidate_dirs.push(PathBuf::from(pf).join("Roblox").join("Versions"));
            }
        }

        let mut results = Vec::new();
        for versions_dir in candidate_dirs {
            if !versions_dir.exists() {
                continue;
            }
            if let Ok(entries) = fs::read_dir(&versions_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() && path.join("RobloxPlayerBeta.exe").is_file() {
                        if !results.contains(&path) {
                            results.push(path);
                        }
                    }
                }
            }
        }
        results
    }

    /// Returns all locally installed Roblox Player (`RobloxPlayerBeta.exe`) versions sorted newest-first.
    /// Strictly excludes Roblox Studio (`RobloxStudioBeta.exe`) installations.
    pub fn list_installed_player_versions() -> Vec<InstalledPlayerVersion> {
        let state = AppState::load_raw();
        let dirs = Self::get_all_installed_version_dirs();
        let mut versions = Vec::with_capacity(dirs.len());

        for dir in dirs {
            let player_exe = dir.join("RobloxPlayerBeta.exe");
            if !player_exe.is_file() {
                continue;
            }
            let version_guid = dir
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "version-local".to_string());
            let modified_secs = player_exe
                .metadata()
                .and_then(|m| m.modified())
                .or_else(|_| dir.metadata().and_then(|m| m.modified()))
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let installed_secs = dir
                .metadata()
                .and_then(|m| m.created())
                .or_else(|_| player_exe.metadata().and_then(|m| m.created()))
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(modified_secs);
            let is_latest_cached = state.cached_version_guid.as_deref() == Some(version_guid.as_str());

            versions.push(InstalledPlayerVersion {
                version_guid,
                path: dir,
                modified_secs,
                installed_secs,
                is_latest_cached,
            });
        }

        versions.sort_by(|a, b| b.modified_secs.cmp(&a.modified_secs));
        versions
    }

    /// Resolves the target Roblox Player version to launch, honoring `config.pinned_player_version` if set.
    /// Strictly applies to Roblox Player (`RobloxPlayerBeta.exe`) and never affects Roblox Studio.
    pub fn resolve_player_version_for_launch(config: &crate::config::AppConfig) -> Option<(String, PathBuf)> {
        if let Some(ref pinned) = config.pinned_player_version {
            let pinned_trimmed = pinned.trim();
            if !pinned_trimmed.is_empty() {
                for dir in Self::get_all_installed_version_dirs() {
                    let folder_name = dir
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    if folder_name.eq_ignore_ascii_case(pinned_trimmed)
                        && dir.join("RobloxPlayerBeta.exe").is_file()
                    {
                        let _ = Self::ensure_app_settings_xml(&dir);
                        return Some((folder_name, dir));
                    }
                }
                // Check direct `%LocalAppData%\Roblox\Versions\<pinned>`
                let direct_candidate = Paths::roblox_versions_dir().join(pinned_trimmed);
                if direct_candidate.join("RobloxPlayerBeta.exe").is_file() {
                    let _ = Self::ensure_app_settings_xml(&direct_candidate);
                    return Some((pinned_trimmed.to_string(), direct_candidate));
                }
                // Not yet downloaded locally; return None so `FastLaunchEngine::launch` downloads the pinned build
                return None;
            }
        }
        Self::get_installed_version_fast()
    }

    /// Fast local version lookup with O(1) directory-mtime validated cache before scanning disk.
    pub fn get_installed_version_fast() -> Option<(String, PathBuf)> {
        let versions_mtime = Self::dir_mtime_ms(&Paths::roblox_versions_dir());
        let state = AppState::load_raw();

        if versions_mtime.is_some() && state.cached_versions_dir_mtime_ms == versions_mtime {
            if let Some(ref dir) = state.cached_version_dir {
                if dir.join("RobloxPlayerBeta.exe").is_file() {
                    let _ = Self::ensure_app_settings_xml(dir);
                    let name = dir
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| state.cached_version_guid.clone().unwrap_or_else(|| "Roblox".to_string()));
                    return Some((name, dir.clone()));
                }
            }
        }

        if let Some((name, path)) = Self::find_local_installed_version() {
            return Some((name, path));
        }

        if let Some(ref dir) = state.cached_version_dir {
            if dir.join("RobloxPlayerBeta.exe").is_file() {
                let _ = Self::ensure_app_settings_xml(dir);
                let name = dir
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| state.cached_version_guid.clone().unwrap_or_else(|| "Roblox".to_string()));
                return Some((name, dir.clone()));
            }
        }

        None
    }

    /// Finds the latest installed local Roblox directory
    pub fn find_local_installed_version() -> Option<(String, PathBuf)> {
        let versions_dir_main = Paths::roblox_versions_dir();
        let versions_mtime = Self::dir_mtime_ms(&versions_dir_main);
        let mut candidate_dirs = vec![versions_dir_main];
        if !Paths::has_test_roblox_versions_dir() {
            candidate_dirs.push(Paths::bloxstrap_versions_dir());
            if let Ok(pf86) = std::env::var("ProgramFiles(x86)") {
                candidate_dirs.push(PathBuf::from(pf86).join("Roblox").join("Versions"));
            }
            if let Ok(pf) = std::env::var("ProgramFiles") {
                candidate_dirs.push(PathBuf::from(pf).join("Roblox").join("Versions"));
            }
        }

        let mut candidate = None;
        let mut latest_time = std::time::SystemTime::UNIX_EPOCH;

        for versions_dir in candidate_dirs {
            if !versions_dir.exists() {
                continue;
            }

            if let Ok(entries) = fs::read_dir(&versions_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        let player_exe = path.join("RobloxPlayerBeta.exe");
                        if player_exe.is_file() {
                            // Check the actual executable's modification timestamp for true latest version
                            let modified = player_exe
                                .metadata()
                                .and_then(|m| m.modified())
                                .or_else(|_| entry.metadata().and_then(|m| m.modified()))
                                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);

                            if modified >= latest_time {
                                latest_time = modified;
                                let folder_name = entry.file_name().to_string_lossy().to_string();
                                candidate = Some((folder_name, path));
                            }
                        }
                    }
                }
            }
        }

        if let Some((ref folder_name, ref path)) = candidate {
            let _ = Self::ensure_app_settings_xml(path);
            let mut state = AppState::load_raw();
            if state.cached_version_dir.as_ref() != Some(path)
                || state.cached_version_guid.as_ref() != Some(folder_name)
                || state.cached_versions_dir_mtime_ms != versions_mtime
            {
                if let Some(old_guid) = state.cached_version_guid.clone() {
                    if !old_guid.eq_ignore_ascii_case(folder_name) {
                        let old_dir = state
                            .cached_version_dir
                            .clone()
                            .unwrap_or_else(|| Paths::roblox_versions_dir().join(&old_guid));
                        if old_dir.join("RobloxPlayerBeta.exe").is_file()
                            && !old_dir.join("RobloxStudioBeta.exe").is_file()
                        {
                            let auto_retain = crate::config::AppConfig::load().auto_pin_on_update;
                            Self::record_previous_player_version_on_update(
                                &mut state,
                                Some(&old_guid),
                                folder_name,
                                auto_retain,
                            );
                        }
                    }
                }
                state.cached_version_dir = Some(path.clone());
                state.cached_version_guid = Some(folder_name.clone());
                state.cached_versions_dir_mtime_ms = versions_mtime;
                let _ = state.save();
            }
        }

        candidate
    }

    /// Returns all local directories containing a valid `RobloxStudioBeta.exe` installation
    #[allow(dead_code)]
    pub fn get_all_installed_studio_dirs() -> Vec<PathBuf> {
        let mut candidate_dirs = Vec::new();

        // 1. Direct LocalAppData Studio location (%LocalAppData%\Roblox Studio)
        let default_studio = Paths::roblox_studio_dir();
        if default_studio.join("RobloxStudioBeta.exe").is_file() {
            candidate_dirs.push(default_studio.clone());
        }

        #[cfg(test)]
        {
            if Paths::roblox_studio_dir() != Paths::local_app_data().join("Roblox Studio") {
                return candidate_dirs;
            }
        }

        // 2. Scan standard Roblox and Bloxstrap versions directories
        let mut version_roots = vec![
            Paths::roblox_versions_dir(),
            Paths::bloxstrap_versions_dir(),
        ];
        if let Ok(pf86) = std::env::var("ProgramFiles(x86)") {
            let base86 = PathBuf::from(pf86);
            version_roots.push(base86.join("Roblox").join("Versions"));
            version_roots.push(base86.join("Roblox Studio"));
        }
        if let Ok(pf) = std::env::var("ProgramFiles") {
            let base = PathBuf::from(pf);
            version_roots.push(base.join("Roblox").join("Versions"));
            version_roots.push(base.join("Roblox Studio"));
        }

        for root in version_roots {
            if !root.exists() {
                continue;
            }
            if root.join("RobloxStudioBeta.exe").is_file() && !candidate_dirs.contains(&root) {
                candidate_dirs.push(root.clone());
            }
            if let Ok(entries) = fs::read_dir(&root) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() && path.join("RobloxStudioBeta.exe").is_file() {
                        if !candidate_dirs.contains(&path) {
                            candidate_dirs.push(path);
                        }
                    }
                }
            }
        }

        // 3. Registry checks
        #[cfg(windows)]
        if !(crate::launcher::gpu_driver::is_test_harness_active()
            && std::env::var_os("OXIDESTRAP_TEST_NO_HOST_STUDIO").is_some())
        {
            let reg_keys: [(&str, Option<&str>); 4] = [
                (r"Software\Classes\roblox-studio\shell\open\command", None),
                (r"Software\Classes\Roblox.Place\shell\open\command", None),
                (r"Software\Roblox\RobloxStudio", Some("InstallLocation")),
                (r"Software\Roblox\RobloxStudio", Some("StudioDirectory")),
            ];
            for (key, val_name) in reg_keys {
                if let Some(cmd) = query_hkcu_string(key, val_name) {
                    if let Some(exe_path) = extract_exe_from_command(&cmd) {
                        if let Some(parent) = exe_path.parent() {
                            let parent_buf = parent.to_path_buf();
                            if parent_buf.join("RobloxStudioBeta.exe").is_file()
                                && !candidate_dirs.contains(&parent_buf)
                            {
                                candidate_dirs.push(parent_buf);
                            }
                        }
                    }
                }
            }
        }

        // 4. Cached studio directory in AppState
        let state = AppState::load_raw();
        if let Some(ref cached_dir) = state.cached_studio_dir {
            if cached_dir.join("RobloxStudioBeta.exe").is_file() && !candidate_dirs.contains(cached_dir) {
                candidate_dirs.push(cached_dir.clone());
            }
        }

        candidate_dirs
    }

    /// Finds the freshest installed local Roblox Studio installation across LocalAppData, registry, and versions.
    /// Uses an O(1) directory-mtime validated cache to skip multi-root filesystem/registry enumeration on hot launches.
    #[allow(dead_code)]
    pub fn find_local_studio() -> Option<RobloxStudioInfo> {
        let test_override = Paths::has_test_roblox_studio_dir();
        if test_override {
            let test_dir = Paths::roblox_studio_dir();
            let test_exe = test_dir.join("RobloxStudioBeta.exe");
            if test_exe.is_file() {
                let _ = Self::ensure_app_settings_xml(&test_dir);
                let version_name = test_dir
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "Roblox Studio".to_string());
                return Some(RobloxStudioInfo {
                    version_dir: test_dir,
                    exe_path: test_exe,
                    version_name,
                });
            }
            return None;
        }

        let versions_mtime = Self::dir_mtime_ms(&Paths::roblox_versions_dir());
        let mut state = AppState::load_raw();

        if versions_mtime.is_some() && state.cached_studio_versions_dir_mtime_ms == versions_mtime {
            if let (Some(dir), Some(exe), Some(ver)) = (
                &state.cached_studio_dir,
                &state.cached_studio_exe,
                &state.cached_studio_version,
            ) {
                if exe.is_file() {
                    let standalone_exe = Paths::roblox_studio_exe();
                    let standalone_newer = if standalone_exe != *exe && standalone_exe.is_file() {
                        let stand_m = standalone_exe.metadata().and_then(|m| m.modified()).ok();
                        let cached_m = exe.metadata().and_then(|m| m.modified()).ok();
                        match (stand_m, cached_m) {
                            (Some(s), Some(c)) => s > c,
                            _ => false,
                        }
                    } else {
                        false
                    };

                    if !standalone_newer {
                        let _ = Self::ensure_app_settings_xml(dir);
                        return Some(RobloxStudioInfo {
                            version_dir: dir.clone(),
                            exe_path: exe.clone(),
                            version_name: ver.clone(),
                        });
                    }
                }
            }
        }

        let candidate_dirs = Self::get_all_installed_studio_dirs();
        let mut best: Option<(PathBuf, PathBuf, std::time::SystemTime)> = None;

        for dir in candidate_dirs {
            let exe = dir.join("RobloxStudioBeta.exe");
            if exe.is_file() {
                let modified = exe
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::SystemTime::UNIX_EPOCH);

                match &best {
                    Some((_, _, best_time)) if modified > *best_time => {
                        best = Some((dir, exe, modified));
                    }
                    None => {
                        best = Some((dir, exe, modified));
                    }
                    _ => {}
                }
            }
        }

        if let Some((version_dir, exe_path, _)) = best {
            let _ = Self::ensure_app_settings_xml(&version_dir);

            let folder_name = version_dir
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "Roblox Studio".to_string());

            let version_name = if folder_name.starts_with("version-") {
                folder_name
            } else {
                #[cfg(windows)]
                let reg_ver = query_hkcu_string(r"Software\Roblox\RobloxStudio", Some("PreviousVersion"));
                #[cfg(not(windows))]
                let reg_ver: Option<String> = None;

                reg_ver.unwrap_or(folder_name)
            };

            if state.cached_studio_dir.as_ref() != Some(&version_dir)
                || state.cached_studio_exe.as_ref() != Some(&exe_path)
                || state.cached_studio_version.as_ref() != Some(&version_name)
                || state.cached_studio_versions_dir_mtime_ms != versions_mtime
            {
                state.cached_studio_dir = Some(version_dir.clone());
                state.cached_studio_exe = Some(exe_path.clone());
                state.cached_studio_version = Some(version_name.clone());
                state.cached_studio_versions_dir_mtime_ms = versions_mtime;
                let _ = state.save();
            }

            return Some(RobloxStudioInfo {
                version_dir,
                exe_path,
                version_name,
            });
        }

        None
    }

    /// Downloads and installs a specific Roblox version
    pub fn download_and_install<F>(version_hash: &str, progress_cb: F) -> Result<PathBuf, String>
    where
        F: FnMut(f32, &str),
    {
        let cfg = crate::config::AppConfig::load();
        Self::download_and_install_for_channel(version_hash, &cfg.roblox_channel, progress_cb)
    }

    pub fn download_and_install_for_channel<F>(
        version_hash: &str,
        channel: &str,
        mut progress_cb: F,
    ) -> Result<PathBuf, String>
    where
        F: FnMut(f32, &str),
    {
        let target_dir = Paths::roblox_versions_dir().join(version_hash);
        fs::create_dir_all(&target_dir).map_err(|e| e.to_string())?;

        let package_list = Self::fetch_package_list_for_channel(version_hash, channel);
        let total_pkgs = package_list.len().max(1);
        let cdn_primary = Self::cdn_base_for_channel(channel);
        let completed_counter = std::sync::atomic::AtomicUsize::new(0);

        // Pre-create all destination directories sequentially
        for pkg_name in &package_list {
            let sub_dir = Self::package_destination(pkg_name);
            let extract_root = if sub_dir.is_empty() {
                target_dir.clone()
            } else {
                target_dir.join(sub_dir)
            };
            let _ = fs::create_dir_all(&extract_root);
        }

        progress_cb(
            0.15,
            &format!("Downloading & extracting {} Roblox packages in parallel...", total_pkgs),
        );

        let (prog_tx, prog_rx) = std::sync::mpsc::channel::<(f32, String)>();
        let target_dir_ref = &target_dir;
        let agent = crate::fastflags::catalog::DynamicFlagAggregator::create_agent()
            .unwrap_or_else(|_| ureq::agent());
        let agent_ref = &agent;
        let cdn_primary_ref = &cdn_primary;
        let counter_ref = &completed_counter;
        let package_slice = package_list.as_slice();
        let next_idx = AtomicUsize::new(0);
        let aborted = AtomicBool::new(false);
        let first_err: Mutex<Option<String>> = Mutex::new(None);
        let worker_count = package_slice.len().clamp(1, 4);

        let results: Result<(), String> = std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(worker_count);
            for _ in 0..worker_count {
                let tx_worker = prog_tx.clone();
                let next_ref = &next_idx;
                let aborted_ref = &aborted;
                let err_ref = &first_err;
                handles.push(scope.spawn(move || {
                    let mut buf = vec![0u8; PKG_STREAM_BUF_SIZE];
                    loop {
                        if aborted_ref.load(Ordering::Acquire) {
                            break;
                        }
                        let pkg_idx = next_ref.fetch_add(1, Ordering::Relaxed);
                        if pkg_idx >= package_slice.len() {
                            break;
                        }
                        let pkg_name = &package_slice[pkg_idx];
                        let url = format!("{}/{}-{}", cdn_primary_ref, version_hash, pkg_name);
                        let response = match agent_ref
                            .get(&url)
                            .timeout(std::time::Duration::from_secs(60))
                            .call()
                        {
                            Ok(res) => res,
                            Err(_e) if cdn_primary_ref != Self::CDN_BASE => {
                                let root_url =
                                    format!("{}/{}-{}", Self::CDN_BASE, version_hash, pkg_name);
                                match agent_ref
                                    .get(&root_url)
                                    .timeout(std::time::Duration::from_secs(60))
                                    .call()
                                {
                                    Ok(res) => res,
                                    Err(_) => continue,
                                }
                            }
                            Err(_e) => {
                                let fallback_name = if pkg_name == "RobloxApp.zip" {
                                    Some("RobloxPlayer.zip")
                                } else if pkg_name == "RobloxPlayer.zip" {
                                    Some("RobloxApp.zip")
                                } else if pkg_name == "content-textures.zip" {
                                    Some("content-textures2.zip")
                                } else if pkg_name == "content-textures2.zip" {
                                    Some("content-textures.zip")
                                } else {
                                    None
                                };

                                if let Some(alt) = fallback_name {
                                    let alt_url =
                                        format!("{}/{}-{}", cdn_primary_ref, version_hash, alt);
                                    match agent_ref
                                        .get(&alt_url)
                                        .timeout(std::time::Duration::from_secs(60))
                                        .call()
                                    {
                                        Ok(res) => res,
                                        Err(_) => continue,
                                    }
                                } else {
                                    continue;
                                }
                            }
                        };

                        let content_length = response
                            .header("Content-Length")
                            .and_then(|v| v.trim().parse::<u64>().ok());
                        let sub_dir = Self::package_destination(pkg_name);
                        let extract_root = if sub_dir.is_empty() {
                            target_dir_ref.clone()
                        } else {
                            target_dir_ref.join(sub_dir)
                        };

                        if let Err(e) = stream_download_and_extract_zip(
                            response.into_reader(),
                            content_length,
                            pkg_name,
                            pkg_idx,
                            target_dir_ref,
                            &extract_root,
                            &mut buf,
                        ) {
                            aborted_ref.store(true, Ordering::Release);
                            if let Ok(mut g) = err_ref.lock() {
                                if g.is_none() {
                                    *g = Some(e);
                                }
                            }
                            break;
                        }

                        let done = counter_ref.fetch_add(1, Ordering::SeqCst) + 1;
                        let pct = (0.15 + 0.82 * (done as f32 / total_pkgs as f32)).clamp(0.15, 0.98);
                        let _ = tx_worker.send((
                            pct,
                            format!(
                                "Extracted Roblox package ({}/{}) - {}",
                                done, total_pkgs, pkg_name
                            ),
                        ));
                    }
                    drop(tx_worker);
                }));
            }
            drop(prog_tx);

            while let Ok((pct, msg)) = prog_rx.recv() {
                progress_cb(pct, &msg);
            }

            let mut panicked = false;
            for h in handles {
                if h.join().is_err() {
                    panicked = true;
                }
            }
            if let Ok(mut g) = first_err.lock() {
                if let Some(e) = g.take() {
                    return Err(e);
                }
            }
            if panicked {
                return Err("Package installer worker panicked".to_string());
            }
            Ok(())
        });

        results?;

        if !target_dir.join("RobloxPlayerBeta.exe").is_file() {
            return Err("Roblox installation finished without RobloxPlayerBeta.exe.".to_string());
        }

        progress_cb(1.0, "Roblox installation completed!");
        let _ = Self::ensure_app_settings_xml(&target_dir);
        let auto_retain = crate::config::AppConfig::load().auto_pin_on_update;
        let mut state = AppState::load_raw();
        let prior_guid = state
            .cached_version_guid
            .clone()
            .filter(|g| {
                !g.trim().is_empty()
                    && !g.eq_ignore_ascii_case(version_hash)
                    && state.cached_version_dir.as_ref().map_or(true, |d| {
                        !d.join("RobloxStudioBeta.exe").is_file() || d.join("RobloxPlayerBeta.exe").is_file()
                    })
            })
            .or_else(|| {
                Self::list_installed_player_versions()
                    .into_iter()
                    .find(|v| {
                        !v.version_guid.eq_ignore_ascii_case(version_hash)
                            && !v.path.join("RobloxStudioBeta.exe").is_file()
                    })
                    .map(|v| v.version_guid)
            });
        Self::record_previous_player_version_on_update(
            &mut state,
            prior_guid.as_deref(),
            version_hash,
            auto_retain,
        );
        state.cached_version_dir = Some(target_dir.clone());
        state.cached_version_guid = Some(version_hash.to_string());
        state.last_notified_roblox_version = None;
        let _ = state.save();
        Ok(target_dir)
    }

    /// Fetches the latest build and installs all packages from setup.rbxcdn.com
    #[allow(dead_code)]
    pub fn install_latest<F>(progress_cb: F) -> Result<(String, PathBuf), String>
    where
        F: FnMut(f32, &str),
    {
        let cfg = crate::config::AppConfig::load();
        Self::install_latest_for_channel(&cfg.roblox_channel, progress_cb)
    }

    pub fn install_latest_for_channel<F>(
        channel: &str,
        mut progress_cb: F,
    ) -> Result<(String, PathBuf), String>
    where
        F: FnMut(f32, &str),
    {
        let norm_channel = Self::normalize_channel_name(channel);
        progress_cb(
            0.05,
            &format!("Connecting to Roblox CDN (channel {})...", norm_channel),
        );
        let remote = Self::fetch_latest_version_for_channel(&norm_channel)?;
        let guid = remote.client_version_upload.clone();
        progress_cb(
            0.10,
            &format!("Found {} build {}; preparing packages...", norm_channel, guid),
        );
        let path = Self::download_and_install_for_channel(&guid, &norm_channel, |pct, msg| {
            let overall = 0.10 + pct * 0.90;
            progress_cb(overall, msg);
        })?;
        Ok((guid, path))
    }

    pub fn compute_dir_size_bytes(dir: &std::path::Path) -> u64 {
        let mut total = 0u64;
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() {
                    total = total.saturating_add(entry.metadata().map(|m| m.len()).unwrap_or(0));
                } else if path.is_dir() {
                    total = total.saturating_add(Self::compute_dir_size_bytes(&path));
                }
            }
        }
        total
    }

    /// Records the prior working Roblox Player build reference when updating to a different Player build.
    /// Strictly Player-only; never touches Studio.
    pub fn record_previous_player_version_on_update(
        state: &mut AppState,
        previous_guid: Option<&str>,
        new_guid: &str,
        auto_retain: bool,
    ) {
        if !auto_retain {
            return;
        }
        let new_trimmed = new_guid.trim();
        if new_trimmed.is_empty() {
            return;
        }
        if let Some(prev) = previous_guid.map(str::trim).filter(|s| !s.is_empty()) {
            if !prev.eq_ignore_ascii_case(new_trimmed) {
                state.previous_player_version = Some(prev.to_string());
            }
        }
    }

    /// Removes superseded `RobloxPlayerBeta.exe` directories in `versions_root` while strictly
    /// preserving the newest build, any pinned build, any active `cached_version_guid`, and all Studio directories.
    #[allow(dead_code)]
    pub fn prune_old_player_versions_in(
        versions_root: &std::path::Path,
        pinned_version: Option<&str>,
        cached_latest_guid: Option<&str>,
    ) -> Result<(usize, u64), String> {
        Self::prune_old_player_versions_preserving_in(
            versions_root,
            pinned_version,
            cached_latest_guid,
            None,
        )
    }

    /// Removes superseded `RobloxPlayerBeta.exe` directories in `versions_root` while strictly
    /// preserving the newest build, any pinned build, any active `cached_version_guid`,
    /// any `previous_version` rollback target, and all Studio directories.
    pub fn prune_old_player_versions_preserving_in(
        versions_root: &std::path::Path,
        pinned_version: Option<&str>,
        cached_latest_guid: Option<&str>,
        previous_version: Option<&str>,
    ) -> Result<(usize, u64), String> {
        if !versions_root.is_dir() {
            return Ok((0, 0));
        }

        let mut player_dirs: Vec<(String, PathBuf, std::time::SystemTime)> = Vec::new();
        let entries = fs::read_dir(versions_root).map_err(|e| e.to_string())?;
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let player_exe = path.join("RobloxPlayerBeta.exe");
            let studio_exe = path.join("RobloxStudioBeta.exe");
            // Strictly skip Roblox Studio directories or empty/unrecognized folders
            if !player_exe.is_file() || studio_exe.is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            let modified = player_exe
                .metadata()
                .and_then(|m| m.modified())
                .or_else(|_| entry.metadata().and_then(|m| m.modified()))
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            player_dirs.push((name, path, modified));
        }

        // Keep at least the newest installed Player build even if cache is empty
        player_dirs.sort_by(|a, b| b.2.cmp(&a.2));
        let newest_guid = player_dirs.first().map(|v| v.0.clone());

        let mut removed_count = 0usize;
        let mut bytes_freed = 0u64;
        for (guid, path, _) in player_dirs {
            let is_newest = newest_guid.as_deref().map_or(false, |n| n.eq_ignore_ascii_case(&guid));
            let is_pinned = pinned_version.map_or(false, |p| !p.trim().is_empty() && p.trim().eq_ignore_ascii_case(&guid));
            let is_cached = cached_latest_guid.map_or(false, |c| c.eq_ignore_ascii_case(&guid));
            let is_previous = previous_version
                .map_or(false, |p| !p.trim().is_empty() && p.trim().eq_ignore_ascii_case(&guid));
            if is_newest || is_pinned || is_cached || is_previous {
                continue;
            }

            // Refuse to remove any version whose executable is locked / in use
            let exe_path = path.join("RobloxPlayerBeta.exe");
            if fs::OpenOptions::new().write(true).open(&exe_path).is_err() {
                continue;
            }

            let size = Self::compute_dir_size_bytes(&path);
            if fs::remove_dir_all(&path).is_ok() {
                removed_count += 1;
                bytes_freed = bytes_freed.saturating_add(size);
            }
        }
        Ok((removed_count, bytes_freed))
    }

    pub fn prune_old_player_versions(pinned_version: Option<&str>) -> Result<(usize, u64), String> {
        let state = AppState::load_raw();
        Self::prune_old_player_versions_preserving_in(
            &Paths::roblox_versions_dir(),
            pinned_version,
            state.cached_version_guid.as_deref(),
            state.previous_player_version.as_deref(),
        )
    }

    pub fn rollback_to_previous_player_version(
        config: &mut crate::config::AppConfig,
        state: &mut AppState,
    ) -> Result<PlayerRollbackOutcome, String> {
        let outcome = Self::rollback_to_previous_player_version_in(
            &Paths::roblox_versions_dir(),
            config,
            state,
            false,
        )?;
        match outcome {
            PlayerRollbackOutcome::SwitchedLocal { .. } => {
                config
                    .save()
                    .map_err(|e| format!("Failed to save rollback config: {}", e))?;
                state
                    .save()
                    .map_err(|e| format!("Failed to save rollback state: {}", e))?;
                Ok(outcome)
            }
            PlayerRollbackOutcome::NeedsDownload { ref target_version } => {
                // Also check secondary installed Player roots (e.g., Bloxstrap / ProgramFiles)
                for dir in Self::get_all_installed_version_dirs() {
                    let folder_name = dir
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    if folder_name.eq_ignore_ascii_case(target_version)
                        && dir.join("RobloxPlayerBeta.exe").is_file()
                        && !dir.join("RobloxStudioBeta.exe").is_file()
                    {
                        let current_active = config
                            .pinned_player_version
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .or_else(|| {
                                state
                                    .cached_version_guid
                                    .as_deref()
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .map(str::to_string)
                            });
                        let _ = Self::ensure_app_settings_xml(&dir);
                        config.pinned_player_version = Some(folder_name.clone());
                        state.cached_version_guid = Some(folder_name.clone());
                        state.cached_version_dir = Some(dir.clone());
                        if let Some(ref cur) = current_active {
                            if !cur.eq_ignore_ascii_case(&folder_name) {
                                state.previous_player_version = Some(cur.clone());
                            }
                        }
                        config
                            .save()
                            .map_err(|e| format!("Failed to save rollback config: {}", e))?;
                        state
                            .save()
                            .map_err(|e| format!("Failed to save rollback state: {}", e))?;
                        return Ok(PlayerRollbackOutcome::SwitchedLocal {
                            rolled_back_to: folder_name,
                            version_dir: dir,
                            superseded_version: current_active,
                        });
                    }
                }
                Ok(outcome)
            }
        }
    }

    pub fn rollback_to_previous_player_version_in(
        versions_root: &std::path::Path,
        config: &mut crate::config::AppConfig,
        state: &mut AppState,
        persist: bool,
    ) -> Result<PlayerRollbackOutcome, String> {
        let prev_guid = state
            .previous_player_version
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "No previous Roblox Player build is recorded yet.".to_string())?
            .to_string();

        let current_active = config
            .pinned_player_version
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| {
                state
                    .cached_version_guid
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            });

        let mut matched_dir: Option<(String, PathBuf)> = None;
        let direct = versions_root.join(&prev_guid);
        if direct.is_dir() {
            matched_dir = Some((prev_guid.clone(), direct));
        } else if versions_root.is_dir() {
            if let Ok(entries) = fs::read_dir(versions_root) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.is_dir() {
                        let name = entry.file_name().to_string_lossy().to_string();
                        if name.eq_ignore_ascii_case(&prev_guid) {
                            matched_dir = Some((name, p));
                            break;
                        }
                    }
                }
            }
        }

        if let Some((canonical_guid, dir)) = matched_dir {
            let player_exe = dir.join("RobloxPlayerBeta.exe");
            let studio_exe = dir.join("RobloxStudioBeta.exe");
            if studio_exe.is_file() && !player_exe.is_file() {
                return Err(format!(
                    "Version directory '{}' is a Roblox Studio build and cannot be used for Player rollback.",
                    canonical_guid
                ));
            }
            if player_exe.is_file() && !studio_exe.is_file() {
                let _ = Self::ensure_app_settings_xml(&dir);
                config.pinned_player_version = Some(canonical_guid.clone());
                state.cached_version_guid = Some(canonical_guid.clone());
                state.cached_version_dir = Some(dir.clone());
                if let Some(ref cur) = current_active {
                    if !cur.eq_ignore_ascii_case(&canonical_guid) {
                        state.previous_player_version = Some(cur.clone());
                    }
                }
                if persist {
                    config
                        .save()
                        .map_err(|e| format!("Failed to save rollback config: {}", e))?;
                    state
                        .save()
                        .map_err(|e| format!("Failed to save rollback state: {}", e))?;
                }
                return Ok(PlayerRollbackOutcome::SwitchedLocal {
                    rolled_back_to: canonical_guid,
                    version_dir: dir,
                    superseded_version: current_active,
                });
            }
        }

        Ok(PlayerRollbackOutcome::NeedsDownload {
            target_version: prev_guid,
        })
    }
}

pub struct RobloxStudioUpdater;

impl RobloxStudioUpdater {
    pub const STUDIO_API_URL_64: &'static str =
        "https://clientsettings.roblox.com/v2/client-version/WindowsStudio64";
    pub const STUDIO_API_URL_LEGACY: &'static str =
        "https://clientsettings.roblox.com/v2/client-version/WindowsStudio";
    pub const CDN_BASE: &'static str = RobloxUpdater::CDN_BASE;

    pub const STUDIO_PACKAGES: &'static [&'static str] = &[
        "RobloxStudio.zip",
        "ApplicationConfig.zip",
        "Libraries.zip",
        "LibrariesQt5.zip",
        "BuiltInPlugins.zip",
        "BuiltInStandalonePlugins.zip",
        "Plugins.zip",
        "StudioFonts.zip",
        "WebView2.zip",
        "redist.zip",
        "shaders.zip",
        "ssl.zip",
        "content-avatar.zip",
        "content-configs.zip",
        "content-fonts.zip",
        "content-models.zip",
        "content-qt_translations.zip",
        "content-sky.zip",
        "content-sounds.zip",
        "content-studio_svg_textures.zip",
        "content-terrain.zip",
        "content-textures2.zip",
        "content-textures3.zip",
        "content-api-docs.zip",
        "content-platform-fonts.zip",
        "content-platform-dictionaries.zip",
        "extracontent-luapackages.zip",
        "extracontent-models.zip",
        "extracontent-scripts.zip",
        "extracontent-textures.zip",
        "extracontent-translations.zip",
        "studiocontent-models.zip",
        "studiocontent-textures.zip",
    ];

    /// Maps a Roblox Studio package `.zip` archive to its relative target folder inside the Studio installation directory.
    pub fn package_destination(pkg_name: &str) -> &'static str {
        RobloxUpdater::package_destination(pkg_name)
    }

    /// Queries Roblox CDN for the latest official 64-bit Roblox Studio version (`WindowsStudio64`, with `WindowsStudio` fallback).
    pub fn fetch_latest_studio_version() -> Result<ClientVersionResponse, String> {
        Self::fetch_latest_studio_version_with_timeout(std::time::Duration::from_secs(8))
    }

    pub fn fetch_latest_studio_version_with_timeout(
        timeout: std::time::Duration,
    ) -> Result<ClientVersionResponse, String> {
        let agent = crate::fastflags::catalog::DynamicFlagAggregator::create_agent()
            .unwrap_or_else(|_| ureq::agent());

        let try_url = |url: &str| -> Result<ClientVersionResponse, String> {
            let resp = agent
                .get(url)
                .set(
                    "User-Agent",
                    concat!("OxideStrap/", env!("CARGO_PKG_VERSION"), " (Windows NT 10.0; Win64; x64; RobloxStudioBootstrapper)"),
                )
                .timeout(timeout)
                .call()
                .map_err(|e| format!("Network request failed: {}", e))?;

            resp.into_json::<ClientVersionResponse>()
                .map_err(|e| format!("Failed to parse Studio version JSON: {}", e))
        };

        match try_url(Self::STUDIO_API_URL_64) {
            Ok(parsed) => Ok(parsed),
            Err(_) => try_url(Self::STUDIO_API_URL_LEGACY),
        }
    }

    /// Queries `{version_hash}-rbxPkgManifest.txt` on `setup.rbxcdn.com` for all Studio `.zip` packages.
    pub fn fetch_studio_package_list(version_hash: &str) -> Vec<String> {
        let manifest_url = format!("{}/{}-rbxPkgManifest.txt", Self::CDN_BASE, version_hash);
        let agent = crate::fastflags::catalog::DynamicFlagAggregator::create_agent()
            .unwrap_or_else(|_| ureq::agent());
        if let Ok(resp) = agent
            .get(&manifest_url)
            .timeout(std::time::Duration::from_secs(8))
            .call()
        {
            if let Ok(text) = resp.into_string() {
                let mut pkgs = Vec::new();
                for line in text.lines() {
                    let trimmed = line.trim();
                    if trimmed.ends_with(".zip") {
                        // Skip executing or downloading redundant standalone WebView2 runtime installer exe archive
                        if trimmed.eq_ignore_ascii_case("WebView2RuntimeInstaller.zip") {
                            continue;
                        }
                        pkgs.push(trimmed.to_string());
                    }
                }
                if !pkgs.is_empty() {
                    return pkgs;
                }
            }
        }
        Self::STUDIO_PACKAGES.iter().map(|s| s.to_string()).collect()
    }

    #[cfg(windows)]
    fn update_studio_registry(version_hash: &str, studio_dir: &std::path::Path) {
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return;
        }
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::System::Registry::{
            RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
            KEY_WRITE, REG_SZ,
        };

        let wide_null = |s: &str| -> Vec<u16> {
            OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
        };

        let set_sz = |hkey: HKEY, name: Option<&str>, val: &str| unsafe {
            let name_w = name.map(wide_null);
            let name_ptr = name_w.as_ref().map(|v| v.as_ptr()).unwrap_or(std::ptr::null());
            let val_w = wide_null(val);
            let _ = RegSetValueExW(
                hkey,
                name_ptr,
                0,
                REG_SZ,
                val_w.as_ptr() as *const u8,
                (val_w.len() * 2) as u32,
            );
        };

        unsafe {
            // 1. Update HKCU\Software\Roblox\RobloxStudio metadata
            let studio_key = wide_null(r"Software\Roblox\RobloxStudio");
            let mut hkey: HKEY = std::ptr::null_mut();
            let mut disp = 0u32;
            if RegCreateKeyExW(
                HKEY_CURRENT_USER,
                studio_key.as_ptr(),
                0,
                std::ptr::null_mut(),
                0,
                KEY_WRITE | KEY_READ,
                std::ptr::null(),
                &mut hkey,
                &mut disp,
            ) == 0
            {
                set_sz(hkey, Some("PreviousVersion"), version_hash);
                set_sz(hkey, Some("StudioDirectory"), &studio_dir.to_string_lossy());
                set_sz(
                    hkey,
                    Some("ContentFolder"),
                    &studio_dir.join("content").to_string_lossy(),
                );
                RegCloseKey(hkey);
            }

            // 2. Register HKCU\Software\Classes\roblox-studio\shell\open\command:
            // Preserve OxideStrap's Studio Edit URI interceptor whenever OxideStrap is already installed/registered,
            // falling back to direct RobloxStudioBeta.exe only on standalone non-OxideStrap setups.
            let oxidestrap_exe = crate::installer::Installer::get_target_exe_path();
            if crate::installer::registry::RegistryManager::is_registered(&oxidestrap_exe) {
                let _ = crate::installer::registry::RegistryManager::register_studio_protocols(&oxidestrap_exe);
            } else {
                let studio_exe = studio_dir.join("RobloxStudioBeta.exe");
                if studio_exe.is_file() {
                    let proto_base = wide_null(r"Software\Classes\roblox-studio");
                    let mut hp_base: HKEY = std::ptr::null_mut();
                    if RegCreateKeyExW(
                        HKEY_CURRENT_USER,
                        proto_base.as_ptr(),
                        0,
                        std::ptr::null_mut(),
                        0,
                        KEY_WRITE | KEY_READ,
                        std::ptr::null(),
                        &mut hp_base,
                        &mut disp,
                    ) == 0
                    {
                        set_sz(hp_base, None, "URL: Roblox Studio Protocol");
                        set_sz(hp_base, Some("URL Protocol"), "");
                        RegCloseKey(hp_base);
                    }

                    let proto_cmd = wide_null(r"Software\Classes\roblox-studio\shell\open\command");
                    let mut hp_cmd: HKEY = std::ptr::null_mut();
                    if RegCreateKeyExW(
                        HKEY_CURRENT_USER,
                        proto_cmd.as_ptr(),
                        0,
                        std::ptr::null_mut(),
                        0,
                        KEY_WRITE | KEY_READ,
                        std::ptr::null(),
                        &mut hp_cmd,
                        &mut disp,
                    ) == 0
                    {
                        let cmd_str = format!("\"{}\" %1", studio_exe.to_string_lossy());
                        set_sz(hp_cmd, None, &cmd_str);
                        RegCloseKey(hp_cmd);
                    }
                }
            }
        }
    }

    #[cfg(not(windows))]
    fn update_studio_registry(_version_hash: &str, _studio_dir: &std::path::Path) {}

    /// Downloads and extracts a specific Roblox Studio build (`RobloxStudioBeta.exe` and all Studio packages)
    /// into `%LocalAppData%\Roblox\Versions\{version_hash}`, preserving Studio `ClientAppSettings.json`.
    pub fn download_and_install_studio<F>(version_hash: &str, mut progress_cb: F) -> Result<PathBuf, String>
    where
        F: FnMut(f32, &str) + Send,
    {
        let previous_studio = RobloxUpdater::find_local_studio();
        let target_dir = Paths::roblox_versions_dir().join(version_hash);
        fs::create_dir_all(&target_dir).map_err(|e| e.to_string())?;

        let package_list = Self::fetch_studio_package_list(version_hash);
        let total_pkgs = package_list.len().max(1);
        let completed_counter = std::sync::atomic::AtomicUsize::new(0);

        for pkg_name in &package_list {
            let sub_dir = Self::package_destination(pkg_name);
            let extract_root = if sub_dir.is_empty() {
                target_dir.clone()
            } else {
                target_dir.join(sub_dir)
            };
            let _ = fs::create_dir_all(&extract_root);
        }

        progress_cb(
            0.12,
            &format!(
                "Downloading & extracting {} Roblox Studio packages in parallel...",
                total_pkgs
            ),
        );

        let (prog_tx, prog_rx) = std::sync::mpsc::channel::<(f32, String)>();
        let target_dir_ref = &target_dir;
        let agent = crate::fastflags::catalog::DynamicFlagAggregator::create_agent()
            .unwrap_or_else(|_| ureq::agent());
        let agent_ref = &agent;
        let counter_ref = &completed_counter;
        let package_slice = package_list.as_slice();
        let next_idx = AtomicUsize::new(0);
        let aborted = AtomicBool::new(false);
        let first_err: Mutex<Option<String>> = Mutex::new(None);
        let worker_count = package_slice.len().clamp(1, 4);

        let results: Result<(), String> = std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(worker_count);
            for _ in 0..worker_count {
                let tx_worker = prog_tx.clone();
                let next_ref = &next_idx;
                let aborted_ref = &aborted;
                let err_ref = &first_err;
                handles.push(scope.spawn(move || {
                    let mut buf = vec![0u8; PKG_STREAM_BUF_SIZE];
                    loop {
                        if aborted_ref.load(Ordering::Acquire) {
                            break;
                        }
                        let pkg_idx = next_ref.fetch_add(1, Ordering::Relaxed);
                        if pkg_idx >= package_slice.len() {
                            break;
                        }
                        let pkg_name = &package_slice[pkg_idx];
                        let url = format!("{}/{}-{}", Self::CDN_BASE, version_hash, pkg_name);
                        let response = match agent_ref
                            .get(&url)
                            .timeout(std::time::Duration::from_secs(90))
                            .call()
                        {
                            Ok(res) => res,
                            Err(e) => {
                                if pkg_name == "RobloxStudio.zip" {
                                    aborted_ref.store(true, Ordering::Release);
                                    if let Ok(mut g) = err_ref.lock() {
                                        if g.is_none() {
                                            *g = Some(format!(
                                                "Failed to download core {}: {}",
                                                pkg_name, e
                                            ));
                                        }
                                    }
                                    break;
                                }
                                continue;
                            }
                        };

                        let content_length = response
                            .header("Content-Length")
                            .and_then(|v| v.trim().parse::<u64>().ok());
                        let sub_dir = Self::package_destination(pkg_name);
                        let extract_root = if sub_dir.is_empty() {
                            target_dir_ref.clone()
                        } else {
                            target_dir_ref.join(sub_dir)
                        };

                        if let Err(e) = stream_download_and_extract_zip(
                            response.into_reader(),
                            content_length,
                            pkg_name,
                            pkg_idx,
                            target_dir_ref,
                            &extract_root,
                            &mut buf,
                        ) {
                            aborted_ref.store(true, Ordering::Release);
                            if let Ok(mut g) = err_ref.lock() {
                                if g.is_none() {
                                    *g = Some(format!("Studio package {}: {}", pkg_name, e));
                                }
                            }
                            break;
                        }

                        let done = counter_ref.fetch_add(1, Ordering::SeqCst) + 1;
                        let pct = (0.12 + 0.85 * (done as f32 / total_pkgs as f32)).clamp(0.12, 0.98);
                        let _ = tx_worker.send((
                            pct,
                            format!(
                                "Extracted Studio package ({}/{}) - {}",
                                done, total_pkgs, pkg_name
                            ),
                        ));
                    }
                    drop(tx_worker);
                }));
            }
            drop(prog_tx);

            while let Ok((pct, msg)) = prog_rx.recv() {
                progress_cb(pct, &msg);
            }

            let mut panicked = false;
            for h in handles {
                if h.join().is_err() {
                    panicked = true;
                }
            }
            if let Ok(mut g) = first_err.lock() {
                if let Some(e) = g.take() {
                    return Err(e);
                }
            }
            if panicked {
                return Err("Studio package installer worker panicked".to_string());
            }
            Ok(())
        });

        results?;

        let studio_exe = target_dir.join("RobloxStudioBeta.exe");
        if !studio_exe.is_file() {
            return Err("Studio installation finished without RobloxStudioBeta.exe.".to_string());
        }

        // Preserve any previous Studio ClientAppSettings.json if the new version folder doesn't have one yet
        let new_client_settings = target_dir.join("ClientSettings").join("ClientAppSettings.json");
        if !new_client_settings.exists() {
            if let Some(prev) = previous_studio {
                let old_settings = prev.version_dir.join("ClientSettings").join("ClientAppSettings.json");
                if old_settings.is_file() {
                    if let Some(parent) = new_client_settings.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    let _ = fs::copy(&old_settings, &new_client_settings);
                }
            }
        }

        let _ = RobloxUpdater::ensure_app_settings_xml(&target_dir);
        Self::update_studio_registry(version_hash, &target_dir);

        let mut state = AppState::load_raw();
        state.cached_studio_dir = Some(target_dir.clone());
        state.cached_studio_exe = Some(studio_exe);
        state.cached_studio_version = Some(version_hash.to_string());
        state.last_notified_studio_version = None;
        let _ = state.save();

        progress_cb(1.0, "Roblox Studio installation completed!");
        Ok(target_dir)
    }

    /// Queries the latest official 64-bit Roblox Studio version and downloads/installs it from `setup.rbxcdn.com`.
    pub fn install_latest_studio<F>(mut progress_cb: F) -> Result<(String, PathBuf), String>
    where
        F: FnMut(f32, &str) + Send,
    {
        progress_cb(0.05, "Connecting to Roblox Studio CDN...");
        let remote = Self::fetch_latest_studio_version()?;
        let guid = remote.client_version_upload.clone();
        progress_cb(
            0.10,
            &format!("Found latest Roblox Studio build {}; preparing packages...", guid),
        );
        let path = Self::download_and_install_studio(&guid, |pct, msg| {
            let overall = 0.10 + pct * 0.90;
            progress_cb(overall, msg);
        })?;
        Ok((guid, path))
    }
}

pub struct OxideStrapUpdater;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OxideStrapReleaseInfo {
    pub tag_name: String,
    pub html_url: String,
    pub is_newer: bool,
    pub asset_name: Option<String>,
    pub download_url: Option<String>,
    /// Exact byte size GitHub reports for the selected asset (used to reject partial / mid-upload downloads).
    pub asset_size: Option<u64>,
    /// Lowercase hex SHA-256 digest GitHub reports for the selected asset (used to reject swapped / stale binaries).
    pub asset_sha256: Option<String>,
    /// Set when a newer release exists but is still being published (assets missing / uploading).
    pub pending_publish_tag: Option<String>,
}

/// Minimal GitHub release asset metadata (`GET /repos/{owner}/{repo}/releases`).
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct GhAsset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default = "GhAsset::default_state")]
    pub state: String,
    #[serde(default)]
    pub digest: Option<String>,
}

impl GhAsset {
    fn default_state() -> String {
        "uploaded".to_string()
    }

    fn sha256_hex(&self) -> Option<String> {
        self.digest
            .as_deref()
            .and_then(|d| d.strip_prefix("sha256:"))
            .map(|h| h.trim().to_ascii_lowercase())
            .filter(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()))
    }
}

/// Minimal GitHub release metadata (`GET /repos/{owner}/{repo}/releases`).
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct GhRelease {
    pub tag_name: String,
    #[serde(default)]
    pub html_url: Option<String>,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub assets: Vec<GhAsset>,
}

impl OxideStrapUpdater {
    pub const CURRENT_VERSION: &'static str = concat!("v", env!("CARGO_PKG_VERSION"));
    /// Every official release must contain all of these assets before any client is offered the update.
    pub const REQUIRED_RELEASE_ASSETS: [&'static str; 3] =
        ["OxideStrap-Installer.exe", "OxideStrap-x64.exe", "OxideStrap-x32.exe"];
    pub const GITHUB_REPO: &'static str = "AndrewPoke1232/oxidestrap";
    #[allow(dead_code)]
    pub const GITHUB_RELEASES_URL: &'static str = "https://github.com/AndrewPoke1232/oxidestrap/releases";
    #[allow(dead_code)]
    pub const GITHUB_API_URL: &'static str = "https://api.github.com/repos/AndrewPoke1232/oxidestrap/releases/latest";

    /// Normalizes user input such as `"https://github.com/myuser/oxidestrap/"` or `"myuser/oxidestrap.git"`
    /// into a clean `"owner/repo"` slug. Falls back to `GITHUB_REPO` if invalid.
    pub fn normalize_repo_slug(input: &str) -> String {
        let mut s = input.trim();
        if let Some(rest) = s.strip_prefix("https://github.com/") {
            s = rest;
        } else if let Some(rest) = s.strip_prefix("http://github.com/") {
            s = rest;
        } else if let Some(rest) = s.strip_prefix("github.com/") {
            s = rest;
        }
        s = s.trim_matches('/');
        if let Some(rest) = s.strip_suffix("/releases/latest") {
            s = rest;
        } else if let Some(rest) = s.strip_suffix("/releases") {
            s = rest;
        } else if let Some(rest) = s.strip_suffix(".git") {
            s = rest;
        }

        let mut parts = s.split('/').filter(|p| !p.is_empty());
        if let (Some(owner), Some(repo)) = (parts.next(), parts.next()) {
            let valid_part = |p: &str| {
                !p.is_empty()
                    && p.chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
            };
            if valid_part(owner) && valid_part(repo) {
                return format!("{}/{}", owner, repo);
            }
        }
        Self::GITHUB_REPO.to_string()
    }

    pub fn releases_url_for_repo(repo_input: &str) -> String {
        let slug = Self::normalize_repo_slug(repo_input);
        format!("https://github.com/{}/releases", slug)
    }

    #[allow(dead_code)]
    pub fn api_latest_url_for_repo(repo_input: &str) -> String {
        let slug = Self::normalize_repo_slug(repo_input);
        format!("https://api.github.com/repos/{}/releases/latest", slug)
    }

    /// Selects the best matching Windows `.exe` asset from a GitHub Release for the current CPU architecture
    pub fn select_best_exe_asset(assets: &[(String, String)]) -> Option<(String, String)> {
        let is_64 = cfg!(target_pointer_width = "64");

        // Priority 1: Exact architecture launcher binary (e.g. OxideStrap-x64.exe or OxideStrap-x32.exe)
        for (name, url) in assets {
            let lower = name.to_ascii_lowercase();
            if !lower.ends_with(".exe") || lower.contains("installer") {
                continue;
            }
            if is_64 && (lower.contains("x64") || lower.contains("64")) {
                return Some((name.clone(), url.clone()));
            }
            if !is_64 && (lower.contains("x32") || lower.contains("x86") || lower.contains("32")) {
                return Some((name.clone(), url.clone()));
            }
        }

        // Priority 2: Generic OxideStrap.exe (standalone universal x64 binary) on 64-bit hosts
        if is_64 {
            for (name, url) in assets {
                let lower = name.to_ascii_lowercase();
                if lower == "oxidestrap.exe" {
                    return Some((name.clone(), url.clone()));
                }
            }
        }

        // Priority 3: Universal self-contained OxideStrap-Installer.exe (contains both x64 and x32)
        for (name, url) in assets {
            let lower = name.to_ascii_lowercase();
            if lower.ends_with(".exe") && lower.contains("oxidestrap") {
                return Some((name.clone(), url.clone()));
            }
        }

        None
    }

    /// Parse a semantic version string such as "v1.0.0", "1.0.0", or "v1.0.1-beta" into (major, minor, patch)
    pub fn parse_version_tuple(v: &str) -> Option<(u64, u64, u64)> {
        let clean = v.trim().trim_start_matches('v').trim_start_matches('V');
        let mut parts = clean.split('.');
        let major_str: String = parts.next()?.chars().take_while(|c| c.is_ascii_digit()).collect();
        let major = major_str.parse::<u64>().ok()?;
        let minor_str: String = parts.next().unwrap_or("0").chars().take_while(|c| c.is_ascii_digit()).collect();
        let minor = if minor_str.is_empty() { 0 } else { minor_str.parse::<u64>().ok()? };
        let patch_str: String = parts.next().unwrap_or("0").chars().take_while(|c| c.is_ascii_digit()).collect();
        let patch = if patch_str.is_empty() { 0 } else { patch_str.parse::<u64>().ok()? };
        Some((major, minor, patch))
    }

    /// Determines if the remote version string is strictly newer than the current version
    pub fn is_newer_version(remote: &str, current: &str) -> bool {
        if let (Some(r), Some(c)) = (Self::parse_version_tuple(remote), Self::parse_version_tuple(current)) {
            r > c
        } else {
            false
        }
    }

    /// Queries GitHub Releases API for latest published release on the default repository
    #[allow(dead_code)]
    pub fn check_for_updates() -> Result<OxideStrapReleaseInfo, String> {
        Self::check_for_updates_for_repo(Self::GITHUB_REPO)
    }

    /// Lowercase hex SHA-256 of `bytes` (used to verify downloaded updates against GitHub's published asset digest).
    #[allow(dead_code)]
    pub fn sha256_hex(bytes: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(bytes);
        hasher
            .finalize()
            .iter()
            .map(|b| format!("{:02x}", b))
            .collect()
    }

    /// A release is "complete" only when EVERY asset has finished uploading (`state == "uploaded"`), the launcher
    /// executable matching this machine exists with a realistic size, and (for the official repository) the full
    /// set of required assets (`Installer`, `x64`, `x32`) is present. Half-published releases are never offered.
    pub(crate) fn release_assets_complete(assets: &[GhAsset], require_full_set: bool) -> bool {
        const MIN_EXE_BYTES: u64 = 128 * 1024;
        if assets.is_empty() {
            return false;
        }
        if assets.iter().any(|a| !a.state.eq_ignore_ascii_case("uploaded")) {
            return false;
        }
        let pairs: Vec<(String, String)> = assets
            .iter()
            .map(|a| (a.name.clone(), a.browser_download_url.clone()))
            .collect();
        let Some((best_name, _)) = Self::select_best_exe_asset(&pairs) else {
            return false;
        };
        let best_ok = assets
            .iter()
            .find(|a| a.name == best_name)
            .map_or(false, |a| a.size >= MIN_EXE_BYTES);
        if !best_ok {
            return false;
        }
        if require_full_set {
            return Self::REQUIRED_RELEASE_ASSETS.iter().all(|req| {
                assets
                    .iter()
                    .any(|a| a.name.eq_ignore_ascii_case(req) && a.size >= MIN_EXE_BYTES)
            });
        }
        true
    }

    /// Pure (network-free) release selection: returns the newest release that is both newer than `current` AND
    /// fully published. A newer release that is still uploading is reported through `pending_publish_tag`
    /// instead of being offered, so a user can never install a half-published or mid-replacement update.
    pub(crate) fn select_update_candidate(
        releases: Vec<GhRelease>,
        current: &str,
        require_full_set: bool,
        fallback_url: &str,
    ) -> OxideStrapReleaseInfo {
        let mut published: Vec<GhRelease> = releases.into_iter().filter(|r| !r.draft).collect();
        published.sort_by(|a, b| {
            Self::parse_version_tuple(&b.tag_name).cmp(&Self::parse_version_tuple(&a.tag_name))
        });

        let mut pending: Option<String> = None;
        let mut best_not_newer: Option<OxideStrapReleaseInfo> = None;

        for release in published {
            let is_newer = Self::is_newer_version(&release.tag_name, current);
            let ready = Self::release_assets_complete(&release.assets, require_full_set);
            if is_newer && !ready {
                if pending.is_none() {
                    pending = Some(release.tag_name.clone());
                }
                continue;
            }
            if !ready {
                continue;
            }

            let pairs: Vec<(String, String)> = release
                .assets
                .iter()
                .map(|a| (a.name.clone(), a.browser_download_url.clone()))
                .collect();
            let best = Self::select_best_exe_asset(&pairs);
            let meta = best
                .as_ref()
                .and_then(|(n, _)| release.assets.iter().find(|a| &a.name == n));
            let info = OxideStrapReleaseInfo {
                tag_name: release.tag_name.clone(),
                html_url: release
                    .html_url
                    .clone()
                    .unwrap_or_else(|| fallback_url.to_string()),
                is_newer,
                asset_name: best.as_ref().map(|(n, _)| n.clone()),
                download_url: best.as_ref().map(|(_, u)| u.clone()),
                asset_size: meta.map(|m| m.size).filter(|s| *s > 0),
                asset_sha256: meta.and_then(|m| m.sha256_hex()),
                pending_publish_tag: None,
            };

            if is_newer {
                let mut out = info;
                out.pending_publish_tag = pending;
                return out;
            }
            if best_not_newer.is_none() {
                best_not_newer = Some(info);
            }
        }

        let mut out = best_not_newer.unwrap_or_else(|| OxideStrapReleaseInfo {
            tag_name: current.to_string(),
            html_url: fallback_url.to_string(),
            is_newer: false,
            asset_name: None,
            download_url: None,
            asset_size: None,
            asset_sha256: None,
            pending_publish_tag: None,
        });
        out.pending_publish_tag = pending;
        out
    }

    /// Queries the GitHub Releases list (`/releases?per_page=15`, which includes Early Access pre-releases) and
    /// selects the newest FULLY PUBLISHED release newer than the running build (see `select_update_candidate`).
    pub fn check_for_updates_for_repo(repo_input: &str) -> Result<OxideStrapReleaseInfo, String> {
        let slug = Self::normalize_repo_slug(repo_input);
        let fallback_releases_url = Self::releases_url_for_repo(&slug);
        let list_url = format!("https://api.github.com/repos/{}/releases?per_page=15", slug);
        let require_full_set = slug.eq_ignore_ascii_case(Self::GITHUB_REPO);

        let agent = crate::fastflags::catalog::DynamicFlagAggregator::create_agent()
            .unwrap_or_else(|_| ureq::agent());
        let resp = agent
            .get(&list_url)
            .set(
                "User-Agent",
                concat!(
                    "OxideStrap-Launcher/",
                    env!("CARGO_PKG_VERSION"),
                    " (Windows NT 10.0; Win64; x64; EarlyTesting; OxideStrapUpdater)"
                ),
            )
            .set("Accept", "application/vnd.github.v3+json")
            .set("Cache-Control", "no-cache")
            .timeout(std::time::Duration::from_secs(8))
            .call();

        match resp {
            Ok(response) => {
                let releases: Vec<GhRelease> = response
                    .into_json()
                    .map_err(|e| format!("Failed to parse GitHub release JSON: {}", e))?;
                Ok(Self::select_update_candidate(
                    releases,
                    Self::CURRENT_VERSION,
                    require_full_set,
                    &fallback_releases_url,
                ))
            }
            Err(ureq::Error::Status(404, _)) => Ok(Self::select_update_candidate(
                Vec::new(),
                Self::CURRENT_VERSION,
                require_full_set,
                &fallback_releases_url,
            )),
            Err(ureq::Error::Status(403, _)) => {
                Err("GitHub API rate limit reached. Please check releases directly.".to_string())
            }
            Err(ureq::Error::Status(429, _)) => {
                Err("GitHub API rate limit reached (429). Please check releases directly.".to_string())
            }
            Err(e) => Err(format!("Network request failed: {}", e)),
        }
    }

    /// Install path used by the UI: re-queries GitHub RIGHT BEFORE downloading (never trusts metadata from an
    /// earlier check, which may predate a re-upload), then downloads and verifies size + SHA-256 before installing.
    pub fn download_and_apply_verified_update(repo_input: &str) -> Result<PathBuf, String> {
        let fresh = Self::check_for_updates_for_repo(repo_input)?;
        if !fresh.is_newer {
            return Err(match fresh.pending_publish_tag {
                Some(tag) => format!(
                    "{} is still being published (assets uploading). Nothing was installed - please try again in a minute.",
                    tag
                ),
                None => "No newer fully-published release is available right now.".to_string(),
            });
        }
        let url = fresh
            .download_url
            .clone()
            .ok_or_else(|| "The newest release has no matching Windows executable yet.".to_string())?;
        Self::download_and_apply_self_update(&url, fresh.asset_size, fresh.asset_sha256.as_deref())
    }

    /// Streams a self-update HTTP reader directly into `staging_path` using a 64 KB buffer while
    /// incrementally hashing SHA-256, enforcing `max_bytes`, and validating `MZ` PE header + >= 128 KB size.
    /// Automatically deletes `staging_path` on any error before touching `target_exe`.
    fn stream_and_verify_self_update_to_file<R: Read>(
        mut reader: R,
        staging_path: &std::path::Path,
        expected_size: Option<u64>,
        expected_sha256: Option<&str>,
        max_bytes: u64,
    ) -> Result<u64, String> {
        use sha2::{Digest, Sha256};

        let mut staging_guard = TempFileGuard::new(staging_path.to_path_buf());
        let mut hasher = Sha256::new();
        let mut total_bytes: u64 = 0;
        let mut mz_magic = [0u8; 2];
        let mut mz_len = 0usize;

        {
            let file = File::create(staging_path)
                .map_err(|e| format!("Failed to stage downloaded executable: {}", e))?;
            let mut writer = BufWriter::with_capacity(PKG_STREAM_BUF_SIZE, file);
            let mut buf = vec![0u8; PKG_STREAM_BUF_SIZE];

            loop {
                let n = match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(ref e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(format!("Interrupted while downloading update: {}", e)),
                };
                if mz_len < 2 {
                    let take = (2 - mz_len).min(n);
                    mz_magic[mz_len..mz_len + take].copy_from_slice(&buf[..take]);
                    mz_len += take;
                }
                total_bytes = total_bytes.saturating_add(n as u64);
                if total_bytes > max_bytes {
                    return Err(format!(
                        "Update download exceeded maximum size limit ({} bytes). Nothing was installed.",
                        max_bytes
                    ));
                }
                hasher.update(&buf[..n]);
                writer
                    .write_all(&buf[..n])
                    .map_err(|e| format!("Failed to stage downloaded executable: {}", e))?;
            }
            writer
                .flush()
                .map_err(|e| format!("Failed to stage downloaded executable: {}", e))?;
        }

        if let Some(expected) = expected_size {
            if total_bytes != expected {
                return Err(format!(
                    "Update download is incomplete or the release is still being published ({} of {} bytes). Nothing was installed - please try again in a minute.",
                    total_bytes, expected
                ));
            }
        }
        if let Some(expected_hash) = expected_sha256 {
            let actual: String = hasher
                .finalize()
                .iter()
                .map(|b| format!("{:02x}", b))
                .collect();
            if !actual.eq_ignore_ascii_case(expected_hash.trim()) {
                return Err(
                    "Update integrity check failed (SHA-256 mismatch): the release file changed while downloading. Nothing was installed - please check for updates again."
                        .to_string(),
                );
            }
        }

        if total_bytes < 128 * 1024 {
            return Err(format!(
                "Downloaded file is too small ({} bytes) to be a valid OxideStrap executable.",
                total_bytes
            ));
        }
        if mz_len < 2 || &mz_magic != b"MZ" {
            return Err(
                "Downloaded file does not have a valid Windows PE (MZ) executable header."
                    .to_string(),
            );
        }

        staging_guard.disarm();
        Ok(total_bytes)
    }

    /// Downloads a new OxideStrap release `.exe` from GitHub Releases directly to a staged file via 64 KB
    /// streaming, verifies its exact byte size, SHA-256 digest, and Windows PE `MZ` header, and only then
    /// atomically replaces the running executable in-place using NTFS rename (`OxideStrap.exe` -> `.old`).
    /// Nothing is touched on disk unless every integrity check passes.
    pub fn download_and_apply_self_update(
        download_url: &str,
        expected_size: Option<u64>,
        expected_sha256: Option<&str>,
    ) -> Result<PathBuf, String> {
        if !download_url.starts_with("https://github.com/")
            && !download_url.starts_with("https://objects.githubusercontent.com/")
            && !download_url.starts_with("https://release-assets.githubusercontent.com/")
        {
            return Err("Rejected self-update URL: must originate from official GitHub Releases HTTPS domain.".to_string());
        }

        let current_exe = std::env::current_exe()
            .map_err(|e| format!("Failed to locate running OxideStrap executable: {}", e))?;

        let agent = crate::fastflags::catalog::DynamicFlagAggregator::create_agent()
            .unwrap_or_else(|_| ureq::agent());
        let resp = agent
            .get(download_url)
            .set(
                "User-Agent",
                concat!(
                    "OxideStrap-Launcher/",
                    env!("CARGO_PKG_VERSION"),
                    " (Windows; EarlyTesting; SelfUpdater)"
                ),
            )
            .set("Cache-Control", "no-cache")
            .timeout(std::time::Duration::from_secs(45))
            .call()
            .map_err(|e| format!("Failed to download release binary: {}", e))?;

        let staging_path = current_exe.with_extension(format!("exe.update_tmp_{}", std::process::id()));
        Self::stream_and_verify_self_update_to_file(
            resp.into_reader(),
            &staging_path,
            expected_size,
            expected_sha256,
            MAX_SELF_UPDATE_BYTES,
        )?;
        Self::rotate_and_replace_executable_from_staged(&current_exe, &staging_path)?;

        // Also keep %LocalAppData%\OxideStrap\OxideStrap.exe synchronized via file-to-file copy (zero RAM spike)
        let installed_exe = Paths::oxidestrap_dir().join("OxideStrap.exe");
        if installed_exe != current_exe {
            if let Some(parent) = installed_exe.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let installed_staging =
                installed_exe.with_extension(format!("exe.update_tmp_{}", std::process::id()));
            if fs::copy(&current_exe, &installed_staging).is_ok() {
                let _ = Self::rotate_and_replace_executable_from_staged(
                    &installed_exe,
                    &installed_staging,
                );
                let _ = fs::remove_file(&installed_staging);
            }
        }

        Ok(current_exe)
    }

    /// Atomically rotates an executable on Windows (`target_exe` -> `target_exe.old` or a free `.old.<n>` slot
    /// if `.old` is locked by a running `--watch` background process) and moves an already-verified
    /// `staging_path` into `target_exe`.
    fn rotate_and_replace_executable_from_staged(
        target_exe: &std::path::Path,
        staging_path: &std::path::Path,
    ) -> Result<(), String> {
        let parent_dir = target_exe
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."));

        // Opportunistically clean up any old unlocked `.exe.old*` files from earlier updates
        if let Ok(entries) = fs::read_dir(parent_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path == staging_path {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                if name.contains(".exe.old") || name.ends_with(".exe.update_tmp") {
                    let _ = fs::remove_file(path);
                }
            }
        }

        let mut chosen_backup = target_exe.with_extension("exe.old");
        if chosen_backup.exists() && fs::remove_file(&chosen_backup).is_err() {
            // `OxideStrap.exe.old` is currently locked by a running background `--watch` process!
            // First try renaming the locked `.exe.old` out of the way; if not, pick a free `.exe.old.<n>` slot.
            let mut moved_locked = false;
            for i in 1..=32 {
                let alt = target_exe.with_extension(format!("exe.old.{}", i));
                if !alt.exists() || fs::remove_file(&alt).is_ok() {
                    if fs::rename(&chosen_backup, &alt).is_ok() {
                        moved_locked = true;
                        break;
                    } else {
                        chosen_backup = alt;
                        moved_locked = true;
                        break;
                    }
                }
            }
            if !moved_locked {
                let ts = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis();
                chosen_backup = target_exe.with_extension(format!("exe.old.{}", ts));
            }
        }

        if target_exe.exists() {
            fs::rename(target_exe, &chosen_backup).map_err(|e| {
                let _ = fs::remove_file(staging_path);
                format!("Failed to rotate running executable for self-update: {}", e)
            })?;
        }

        if let Err(e) = fs::rename(staging_path, target_exe) {
            let _ = fs::rename(&chosen_backup, target_exe);
            let _ = fs::remove_file(staging_path);
            return Err(format!("Failed to finalize updated executable: {}", e));
        }

        let _ = fs::remove_file(&chosen_backup);
        Ok(())
    }

    /// Atomically rotates an executable on Windows (`target_exe` -> `target_exe.old` or a free `.old.<n>` slot
    /// if `.old` is locked by a running `--watch` background process) and places `new_bytes` at `target_exe`.
    #[allow(dead_code)]
    pub fn rotate_and_replace_executable(target_exe: &std::path::Path, new_bytes: &[u8]) -> Result<(), String> {
        let staging_path = target_exe.with_extension(format!("exe.update_tmp_{}", std::process::id()));
        fs::write(&staging_path, new_bytes)
            .map_err(|e| format!("Failed to stage downloaded executable: {}", e))?;
        Self::rotate_and_replace_executable_from_staged(target_exe, &staging_path)
    }

    /// Verifies that downloaded bytes represent a genuine Windows PE executable (`MZ` header and realistic size)
    #[allow(dead_code)]
    pub fn validate_pe_executable_bytes(bytes: &[u8]) -> Result<(), String> {
        if bytes.len() < 128 * 1024 {
            return Err(format!(
                "Downloaded file is too small ({} bytes) to be a valid OxideStrap executable.",
                bytes.len()
            ));
        }
        if &bytes[0..2] != b"MZ" {
            return Err("Downloaded file does not have a valid Windows PE (MZ) executable header.".to_string());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct UpdaterOxideGuard(PathBuf);
    impl UpdaterOxideGuard {
        fn new(label: &str) -> Self {
            static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
            let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let dir = std::env::temp_dir().join(format!(
                "oxidestrap_updater_ox_{}_{}_{}",
                label,
                std::process::id(),
                seq
            ));
            let _ = fs::remove_dir_all(&dir);
            let _ = fs::create_dir_all(&dir);
            Paths::set_test_oxidestrap_dir(Some(dir.clone()));
            Self(dir)
        }
    }
    impl Drop for UpdaterOxideGuard {
        fn drop(&mut self) {
            Paths::set_test_oxidestrap_dir(None);
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn test_local_version_detection() {
        let _ox_guard = UpdaterOxideGuard::new("local_ver");
        let version = RobloxUpdater::find_local_installed_version();
        if let Some((name, path)) = version {
            assert!(path.join("RobloxPlayerBeta.exe").is_file());
            assert!(!name.is_empty());
        }
    }

    #[test]
    fn test_fetch_latest_version() {
        let _ox_guard = UpdaterOxideGuard::new("fetch_latest");
        let res = RobloxUpdater::fetch_latest_version();
        println!("fetch_latest_version result: {:?}", res);
    }

    #[test]
    fn test_launcher_version_parsing() {
        assert_eq!(OxideStrapUpdater::parse_version_tuple("v0.1.0"), Some((0, 1, 0)));
        assert_eq!(OxideStrapUpdater::parse_version_tuple("0.1.0"), Some((0, 1, 0)));
        assert_eq!(OxideStrapUpdater::parse_version_tuple("v0.10.0"), Some((0, 10, 0)));
        assert_eq!(OxideStrapUpdater::parse_version_tuple("v0.10"), Some((0, 10, 0)));
        assert_eq!(OxideStrapUpdater::parse_version_tuple("0.10v"), Some((0, 10, 0)));
        assert_eq!(OxideStrapUpdater::parse_version_tuple("v1.0.0"), Some((1, 0, 0)));
        assert_eq!(OxideStrapUpdater::parse_version_tuple("1.0.0"), Some((1, 0, 0)));
        assert_eq!(OxideStrapUpdater::parse_version_tuple("v2.3.4"), Some((2, 3, 4)));
        assert_eq!(OxideStrapUpdater::parse_version_tuple("v1.0.1-beta"), Some((1, 0, 1)));
        assert_eq!(OxideStrapUpdater::parse_version_tuple("v0.9.0-rc1"), Some((0, 9, 0)));
        assert_eq!(OxideStrapUpdater::parse_version_tuple("v1.2"), Some((1, 2, 0)));
        assert_eq!(OxideStrapUpdater::parse_version_tuple("invalid"), None);
    }

    #[test]
    fn test_launcher_is_newer_version() {
        assert!(OxideStrapUpdater::is_newer_version("v0.1.1", "v0.1.0"));
        assert!(OxideStrapUpdater::is_newer_version("v0.2.0", "v0.1.0"));
        assert!(!OxideStrapUpdater::is_newer_version("v0.1.0", "v0.1.0"));
        assert!(OxideStrapUpdater::is_newer_version("v0.10.1", "v0.10.0"));
        assert!(OxideStrapUpdater::is_newer_version("v0.11.0", "v0.10.0"));
        assert!(!OxideStrapUpdater::is_newer_version("v0.10.0", "v0.10.0"));
        assert!(!OxideStrapUpdater::is_newer_version("0.10v", "v0.10.0"));
        assert!(!OxideStrapUpdater::is_newer_version("v0.9.9", "v0.10.0"));
        assert!(OxideStrapUpdater::is_newer_version("v1.0.1", "v1.0.0"));
        assert!(OxideStrapUpdater::is_newer_version("v1.0.1-beta", "v1.0.0"));
        assert!(OxideStrapUpdater::is_newer_version("v1.1.0", "v1.0.0"));
        assert!(OxideStrapUpdater::is_newer_version("v2.0.0", "v1.0.0"));
        assert!(!OxideStrapUpdater::is_newer_version("v1.0.0", "v1.0.0"));
        assert!(!OxideStrapUpdater::is_newer_version("v0.9.9", "v1.0.0"));
        assert!(!OxideStrapUpdater::is_newer_version("v0.9.0-rc1", "v1.0.0"));
        assert!(!OxideStrapUpdater::is_newer_version("invalid", "v1.0.0"));
    }

    fn gh_asset(name: &str, size: u64, state: &str, digest: Option<&str>) -> GhAsset {
        GhAsset {
            name: name.to_string(),
            browser_download_url: format!(
                "https://github.com/AndrewPoke1232/oxidestrap/releases/download/vX/{}",
                name
            ),
            size,
            state: state.to_string(),
            digest: digest.map(|d| d.to_string()),
        }
    }

    fn gh_release(tag: &str, draft: bool, assets: Vec<GhAsset>) -> GhRelease {
        GhRelease {
            tag_name: tag.to_string(),
            html_url: Some(format!("https://github.com/AndrewPoke1232/oxidestrap/releases/tag/{}", tag)),
            draft,
            assets,
        }
    }

    fn full_asset_set() -> Vec<GhAsset> {
        let digest = format!("sha256:{}", "ab".repeat(32));
        vec![
            gh_asset("OxideStrap-Installer.exe", 18_000_000, "uploaded", None),
            gh_asset("OxideStrap-x64.exe", 7_000_000, "uploaded", Some(&digest)),
            gh_asset("OxideStrap-x32.exe", 6_700_000, "uploaded", None),
        ]
    }

    #[test]
    fn test_release_without_assets_is_never_offered_and_reports_pending() {
        let info = OxideStrapUpdater::select_update_candidate(
            vec![gh_release("v0.3.0", false, vec![])],
            "v0.2.0",
            true,
            "https://example.invalid/releases",
        );
        assert!(!info.is_newer);
        assert!(info.download_url.is_none());
        assert_eq!(info.pending_publish_tag.as_deref(), Some("v0.3.0"));
    }

    #[test]
    fn test_partial_asset_set_or_unfinished_upload_is_never_offered() {
        // Only the x64 binary was uploaded so far (official repo requires the full set)
        let partial = vec![gh_asset("OxideStrap-x64.exe", 7_000_000, "uploaded", None)];
        let info = OxideStrapUpdater::select_update_candidate(
            vec![gh_release("v0.3.0", false, partial)],
            "v0.2.0",
            true,
            "https://example.invalid/releases",
        );
        assert!(!info.is_newer);
        assert_eq!(info.pending_publish_tag.as_deref(), Some("v0.3.0"));

        // Every asset present but one is still uploading
        let mut in_flight = full_asset_set();
        in_flight[2].state = "starter".to_string();
        let info = OxideStrapUpdater::select_update_candidate(
            vec![gh_release("v0.3.0", false, in_flight)],
            "v0.2.0",
            true,
            "https://example.invalid/releases",
        );
        assert!(!info.is_newer);
        assert_eq!(info.pending_publish_tag.as_deref(), Some("v0.3.0"));

        // Truncated / zero-byte launcher asset
        let mut truncated = full_asset_set();
        truncated[1].size = 0;
        let info = OxideStrapUpdater::select_update_candidate(
            vec![gh_release("v0.3.0", false, truncated)],
            "v0.2.0",
            true,
            "https://example.invalid/releases",
        );
        assert!(!info.is_newer);
    }

    #[test]
    fn test_complete_release_is_offered_with_size_and_sha256() {
        let info = OxideStrapUpdater::select_update_candidate(
            vec![gh_release("v0.3.0", false, full_asset_set())],
            "v0.2.0",
            true,
            "https://example.invalid/releases",
        );
        assert!(info.is_newer);
        assert_eq!(info.tag_name, "v0.3.0");
        assert!(info.download_url.is_some());
        assert_eq!(info.asset_size, Some(7_000_000));
        assert_eq!(info.asset_sha256.as_deref(), Some("ab".repeat(32).as_str()));
        assert!(info.pending_publish_tag.is_none());
    }

    #[test]
    fn test_draft_ignored_and_older_complete_release_offered_while_newest_pending() {
        let info = OxideStrapUpdater::select_update_candidate(
            vec![
                gh_release("v0.4.0", true, full_asset_set()),
                gh_release("v0.3.0", false, vec![]),
                gh_release("v0.2.5", false, full_asset_set()),
            ],
            "v0.2.0",
            true,
            "https://example.invalid/releases",
        );
        assert!(info.is_newer);
        assert_eq!(info.tag_name, "v0.2.5");
        assert_eq!(info.pending_publish_tag.as_deref(), Some("v0.3.0"));
    }

    #[test]
    fn test_fork_repo_with_single_launcher_asset_is_accepted() {
        let assets = vec![gh_asset("OxideStrap-x64.exe", 5_000_000, "uploaded", None)];
        let info = OxideStrapUpdater::select_update_candidate(
            vec![gh_release("v0.3.0", false, assets)],
            "v0.2.0",
            false,
            "https://example.invalid/releases",
        );
        assert!(info.is_newer);
        assert!(info.download_url.is_some());
    }

    #[test]
    fn test_sha256_hex_known_vector_and_digest_parsing() {
        assert_eq!(
            OxideStrapUpdater::sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let upper = gh_asset("a.exe", 1, "uploaded", Some(&format!("sha256:{}", "AB".repeat(32))));
        assert_eq!(upper.sha256_hex().as_deref(), Some("ab".repeat(32).as_str()));
        let bad = gh_asset("a.exe", 1, "uploaded", Some("sha256:nothex"));
        assert!(bad.sha256_hex().is_none());
        let none = gh_asset("a.exe", 1, "uploaded", None);
        assert!(none.sha256_hex().is_none());
    }

    #[test]
    fn test_download_rejects_non_github_urls_before_any_network_or_disk_access() {
        let res = OxideStrapUpdater::download_and_apply_self_update("https://evil.example/OxideStrap.exe", None, None);
        assert!(res.is_err());
    }

    #[test]
    fn test_launcher_check_for_updates_safe() {
        let res = OxideStrapUpdater::check_for_updates();
        match res {
            Ok(info) => {
                assert!(!info.tag_name.is_empty());
                assert!(!info.html_url.is_empty());
            }
            Err(e) => {
                assert!(!e.is_empty());
            }
        }
    }

    #[test]
    fn test_ensure_app_settings_xml_heals_empty_or_corrupt() {
        let temp_dir = std::env::temp_dir().join(format!("test_app_settings_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);
        let xml_path = temp_dir.join("AppSettings.xml");

        // 1. Missing file creates valid xml
        let _ = fs::remove_file(&xml_path);
        assert!(RobloxUpdater::ensure_app_settings_xml(&temp_dir).is_ok());
        let content1 = fs::read_to_string(&xml_path).unwrap();
        assert!(content1.contains("<ContentFolder>content</ContentFolder>"));

        // 2. 0-byte empty file is healed
        fs::write(&xml_path, "").unwrap();
        assert_eq!(fs::metadata(&xml_path).unwrap().len(), 0);
        assert!(RobloxUpdater::ensure_app_settings_xml(&temp_dir).is_ok());
        let content2 = fs::read_to_string(&xml_path).unwrap();
        assert!(content2.contains("<ContentFolder>content</ContentFolder>"));

        // 3. Corrupt file without ContentFolder is healed
        fs::write(&xml_path, "<Settings><Broken/></Settings>").unwrap();
        assert!(RobloxUpdater::ensure_app_settings_xml(&temp_dir).is_ok());
        let content3 = fs::read_to_string(&xml_path).unwrap();
        assert!(content3.contains("<ContentFolder>content</ContentFolder>"));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_extract_exe_from_command() {
        let temp_dir = std::env::temp_dir().join(format!("test_extract_exe_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);
        let fake_exe = temp_dir.join("RobloxStudioModManager.exe");
        fs::write(&fake_exe, b"MZtest").unwrap();

        let cmd_quoted = format!("\"{}\" %1", fake_exe.to_string_lossy());
        let parsed = extract_exe_from_command(&cmd_quoted);
        assert_eq!(parsed, Some(fake_exe.clone()));

        let cmd_unquoted = format!("{} -task EditFile", fake_exe.to_string_lossy());
        let parsed_unquoted = extract_exe_from_command(&cmd_unquoted);
        assert_eq!(parsed_unquoted, Some(fake_exe));

        let invalid = extract_exe_from_command("\"C:\\non_existent_folder\\fake.exe\" %1");
        assert_eq!(invalid, None);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_find_local_studio_in_isolated_dir() {
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                Paths::set_test_roblox_studio_dir(None);
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let temp_dir = std::env::temp_dir().join(format!("test_studio_isolated_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);
        let _guard = Guard(temp_dir.clone());
        let fake_studio_exe = temp_dir.join("RobloxStudioBeta.exe");
        fs::write(&fake_studio_exe, b"MZfake_studio").unwrap();

        Paths::set_test_roblox_studio_dir(Some(temp_dir.clone()));

        let studio_opt = RobloxUpdater::find_local_studio();
        assert!(studio_opt.is_some(), "Studio must be discovered in test directory");
        let studio = studio_opt.unwrap();
        assert_eq!(studio.version_dir, temp_dir);
        assert_eq!(studio.exe_path, fake_studio_exe);
        assert!(temp_dir.join("AppSettings.xml").is_file(), "AppSettings.xml must be ensured");
    }

    #[test]
    fn test_find_local_studio_system_live() {
        let _ox_guard = UpdaterOxideGuard::new("studio_live");
        // Test discovery on actual system if installed
        if let Some(studio) = RobloxUpdater::find_local_studio() {
            assert!(studio.exe_path.is_file(), "Studio executable must exist");
            assert!(studio.version_dir.is_dir(), "Studio directory must exist");
            assert!(!studio.version_name.is_empty(), "Version name must not be empty");
        }
    }

    #[test]
    fn test_github_repo_slug_normalization_and_asset_selection() {
        assert_eq!(
            OxideStrapUpdater::normalize_repo_slug("https://github.com/djuser/OxideStrap/releases"),
            "djuser/OxideStrap"
        );
        assert_eq!(
            OxideStrapUpdater::normalize_repo_slug("djuser/OxideStrap.git"),
            "djuser/OxideStrap"
        );
        assert_eq!(
            OxideStrapUpdater::normalize_repo_slug(""),
            OxideStrapUpdater::GITHUB_REPO
        );

        let assets = vec![
            (
                "OxideStrap-Installer.exe".to_string(),
                "https://github.com/djuser/OxideStrap/releases/download/v1.0.1/OxideStrap-Installer.exe".to_string(),
            ),
            (
                "OxideStrap-x64.exe".to_string(),
                "https://github.com/djuser/OxideStrap/releases/download/v1.0.1/OxideStrap-x64.exe".to_string(),
            ),
            (
                "OxideStrap-x32.exe".to_string(),
                "https://github.com/djuser/OxideStrap/releases/download/v1.0.1/OxideStrap-x32.exe".to_string(),
            ),
        ];
        let picked = OxideStrapUpdater::select_best_exe_asset(&assets).unwrap();
        if cfg!(target_pointer_width = "64") {
            assert_eq!(picked.0, "OxideStrap-x64.exe");
        } else {
            assert_eq!(picked.0, "OxideStrap-x32.exe");
        }

        // PE validation rejects tiny or HTML payloads and accepts valid MZ PE buffers
        assert!(OxideStrapUpdater::validate_pe_executable_bytes(b"<html>404</html>").is_err());
        let mut valid_pe = vec![0u8; 140 * 1024];
        valid_pe[0] = b'M';
        valid_pe[1] = b'Z';
        assert!(OxideStrapUpdater::validate_pe_executable_bytes(&valid_pe).is_ok());
    }

    #[test]
    fn test_roblox_studio_package_destinations_complete() {
        assert_eq!(RobloxStudioUpdater::package_destination("RobloxStudio.zip"), "");
        assert_eq!(RobloxStudioUpdater::package_destination("Libraries.zip"), "");
        assert_eq!(RobloxStudioUpdater::package_destination("LibrariesQt5.zip"), "");
        assert_eq!(RobloxStudioUpdater::package_destination("WebView2.zip"), "");
        assert_eq!(RobloxStudioUpdater::package_destination("redist.zip"), "");
        assert_eq!(
            RobloxStudioUpdater::package_destination("ApplicationConfig.zip"),
            "ApplicationConfig"
        );
        assert_eq!(
            RobloxStudioUpdater::package_destination("BuiltInPlugins.zip"),
            "BuiltInPlugins"
        );
        assert_eq!(
            RobloxStudioUpdater::package_destination("BuiltInStandalonePlugins.zip"),
            "BuiltInStandalonePlugins"
        );
        assert_eq!(RobloxStudioUpdater::package_destination("Plugins.zip"), "Plugins");
        assert_eq!(
            RobloxStudioUpdater::package_destination("StudioFonts.zip"),
            "StudioFonts"
        );
        assert_eq!(
            RobloxStudioUpdater::package_destination("content-qt_translations.zip"),
            "content/qt_translations"
        );
        assert_eq!(
            RobloxStudioUpdater::package_destination("content-studio_svg_textures.zip"),
            "content/studio_svg_textures"
        );
        assert_eq!(
            RobloxStudioUpdater::package_destination("content-api-docs.zip"),
            "content/api_docs"
        );
        assert_eq!(
            RobloxStudioUpdater::package_destination("extracontent-scripts.zip"),
            "ExtraContent/scripts"
        );
        assert_eq!(
            RobloxStudioUpdater::package_destination("studiocontent-models.zip"),
            "StudioContent/models"
        );
        assert_eq!(
            RobloxStudioUpdater::package_destination("studiocontent-textures.zip"),
            "StudioContent/textures"
        );
    }

    #[test]
    fn test_fetch_latest_studio_version_safe() {
        if let Ok(resp) = RobloxStudioUpdater::fetch_latest_studio_version() {
            assert!(resp.client_version_upload.starts_with("version-"));
            assert!(!resp.version.is_empty());
        }
    }

    #[test]
    fn test_updater_dir_mtime_app_settings_and_studio_override() {
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                Paths::set_test_roblox_studio_dir(None);
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_updater_fast_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();
        let _guard = Guard(temp_dir.clone());

        let mt1 = RobloxUpdater::dir_mtime_ms(&temp_dir);
        assert!(mt1.is_some());

        // AppSettings.xml creation + idempotent validation
        RobloxUpdater::ensure_app_settings_xml(&temp_dir).unwrap();
        let xml_path = temp_dir.join("AppSettings.xml");
        assert!(xml_path.is_file());
        let mod1 = fs::metadata(&xml_path).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(25));
        RobloxUpdater::ensure_app_settings_xml(&temp_dir).unwrap();
        assert_eq!(fs::metadata(&xml_path).unwrap().modified().unwrap(), mod1);

        // Studio test override resolves instantly without touching real Studio install
        let fake_exe = temp_dir.join("RobloxStudioBeta.exe");
        fs::write(&fake_exe, b"MZ").unwrap();
        Paths::set_test_roblox_studio_dir(Some(temp_dir.clone()));
        let found = RobloxUpdater::find_local_studio().expect("Studio test override must resolve");
        assert_eq!(found.version_dir, temp_dir);
        assert_eq!(found.exe_path, fake_exe);
    }

    #[test]
    fn test_installed_player_version_formatted_install_date() {
        let with_installed = InstalledPlayerVersion {
            version_guid: "version-abc".to_string(),
            path: PathBuf::from("version-abc"),
            modified_secs: 1_700_000_000,
            installed_secs: 1_700_100_000,
            is_latest_cached: false,
        };
        let fmt_installed = with_installed.formatted_install_date();
        assert_ne!(fmt_installed, "Unknown");
        assert_eq!(fmt_installed.len(), 16);
        assert_eq!(&fmt_installed[4..5], "-");
        assert_eq!(&fmt_installed[7..8], "-");
        assert_eq!(&fmt_installed[10..11], " ");
        assert_eq!(&fmt_installed[13..14], ":");

        let fallback_modified = InstalledPlayerVersion {
            version_guid: "version-def".to_string(),
            path: PathBuf::from("version-def"),
            modified_secs: 1_700_000_000,
            installed_secs: 0,
            is_latest_cached: false,
        };
        assert_ne!(fallback_modified.formatted_install_date(), "Unknown");

        let unknown = InstalledPlayerVersion {
            version_guid: "version-zero".to_string(),
            path: PathBuf::from("version-zero"),
            modified_secs: 0,
            installed_secs: 0,
            is_latest_cached: false,
        };
        assert_eq!(unknown.formatted_install_date(), "Unknown");
    }

    #[test]
    fn test_channel_url_builder_and_old_version_pruner() {
        assert_eq!(RobloxUpdater::normalize_channel_name("  live "), "LIVE");
        assert_eq!(
            RobloxUpdater::version_api_url_for_channel("LIVE"),
            "https://clientsettings.roblox.com/v2/client-version/WindowsPlayer"
        );
        assert_eq!(
            RobloxUpdater::version_api_url_for_channel("zcanary!"),
            "https://clientsettings.roblox.com/v2/client-version/WindowsPlayer/channel/zcanary"
        );
        assert_eq!(
            RobloxUpdater::cdn_base_for_channel("zcanary"),
            "https://setup.rbxcdn.com/channel/zcanary"
        );

        let temp_versions = std::env::temp_dir().join(format!(
            "oxidestrap_prune_versions_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_versions);

        let v_old = temp_versions.join("version-old-001");
        let v_pinned = temp_versions.join("version-pinned-002");
        let v_newest = temp_versions.join("version-new-003");
        let v_studio = temp_versions.join("version-studio-999");

        for dir in [&v_old, &v_pinned, &v_newest, &v_studio] {
            fs::create_dir_all(dir).unwrap();
        }

        fs::write(v_old.join("RobloxPlayerBeta.exe"), vec![1u8; 4096]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(25));
        fs::write(v_pinned.join("RobloxPlayerBeta.exe"), vec![2u8; 2048]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(25));
        fs::write(v_newest.join("RobloxPlayerBeta.exe"), vec![3u8; 2048]).unwrap();
        fs::write(v_studio.join("RobloxStudioBeta.exe"), vec![4u8; 4096]).unwrap();

        let (removed, freed) = RobloxUpdater::prune_old_player_versions_in(
            &temp_versions,
            Some("version-pinned-002"),
            None,
        )
        .unwrap();
        assert_eq!(removed, 1);
        assert!(freed >= 4096);
        assert!(!v_old.exists(), "Older unpinned Player build must be pruned");
        assert!(v_pinned.exists(), "Pinned Player build must be preserved");
        assert!(v_newest.exists(), "Newest Player build must be preserved");
        assert!(v_studio.exists(), "Roblox Studio folder must NEVER be touched");

        let _ = fs::remove_dir_all(&temp_versions);
    }

    #[test]
    fn test_previous_player_version_retention_pruner_and_rollback() {
        let mut state = AppState::default();
        RobloxUpdater::record_previous_player_version_on_update(&mut state, None, "version-aaa", true);
        assert_eq!(state.previous_player_version, None);

        RobloxUpdater::record_previous_player_version_on_update(
            &mut state,
            Some("version-aaa"),
            "version-bbb",
            true,
        );
        assert_eq!(state.previous_player_version.as_deref(), Some("version-aaa"));

        // Reinstalling same build must NOT overwrite previous_player_version
        RobloxUpdater::record_previous_player_version_on_update(
            &mut state,
            Some("version-bbb"),
            "version-bbb",
            true,
        );
        assert_eq!(state.previous_player_version.as_deref(), Some("version-aaa"));

        // auto_pin_on_update = false must NOT overwrite
        RobloxUpdater::record_previous_player_version_on_update(
            &mut state,
            Some("version-bbb"),
            "version-ccc",
            false,
        );
        assert_eq!(state.previous_player_version.as_deref(), Some("version-aaa"));

        let temp_versions = std::env::temp_dir().join(format!(
            "oxidestrap_rollback_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_versions);

        let v_oldest = temp_versions.join("version-oldest-000");
        let v_prev = temp_versions.join("version-prev-001");
        let v_pinned = temp_versions.join("version-pinned-002");
        let v_newest = temp_versions.join("version-newest-003");
        let v_studio = temp_versions.join("version-studio-999");

        for dir in [&v_oldest, &v_prev, &v_pinned, &v_newest, &v_studio] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(v_oldest.join("RobloxPlayerBeta.exe"), vec![1u8; 512]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(v_prev.join("RobloxPlayerBeta.exe"), vec![2u8; 512]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(v_pinned.join("RobloxPlayerBeta.exe"), vec![3u8; 512]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(v_newest.join("RobloxPlayerBeta.exe"), vec![4u8; 512]).unwrap();
        fs::write(v_studio.join("RobloxStudioBeta.exe"), vec![5u8; 512]).unwrap();

        let (removed, _) = RobloxUpdater::prune_old_player_versions_preserving_in(
            &temp_versions,
            Some("version-pinned-002"),
            Some("version-newest-003"),
            Some("version-prev-001"),
        )
        .unwrap();
        assert_eq!(removed, 1);
        assert!(!v_oldest.exists());
        assert!(v_prev.exists());
        assert!(v_pinned.exists());
        assert!(v_newest.exists());
        assert!(v_studio.exists());

        // Local rollback succeeds cleanly
        let mut cfg = crate::config::AppConfig::default();
        let mut st = AppState::default();
        st.cached_version_guid = Some("version-newest-003".to_string());
        st.previous_player_version = Some("version-prev-001".to_string());

        let outcome = RobloxUpdater::rollback_to_previous_player_version_in(
            &temp_versions,
            &mut cfg,
            &mut st,
            false,
        )
        .unwrap();
        assert_eq!(
            outcome,
            PlayerRollbackOutcome::SwitchedLocal {
                rolled_back_to: "version-prev-001".to_string(),
                version_dir: v_prev.clone(),
                superseded_version: Some("version-newest-003".to_string()),
            }
        );
        assert_eq!(cfg.pinned_player_version.as_deref(), Some("version-prev-001"));
        assert_eq!(st.cached_version_guid.as_deref(), Some("version-prev-001"));
        assert_eq!(st.previous_player_version.as_deref(), Some("version-newest-003"));
        assert!(v_prev.join("AppSettings.xml").is_file());

        // Missing version returns NeedsDownload without corrupting pinned_player_version
        let mut cfg2 = crate::config::AppConfig::default();
        let mut st2 = AppState::default();
        st2.previous_player_version = Some("version-missing-404".to_string());
        let missing_outcome = RobloxUpdater::rollback_to_previous_player_version_in(
            &temp_versions,
            &mut cfg2,
            &mut st2,
            false,
        )
        .unwrap();
        assert_eq!(
            missing_outcome,
            PlayerRollbackOutcome::NeedsDownload {
                target_version: "version-missing-404".to_string(),
            }
        );
        assert_eq!(cfg2.pinned_player_version, None);

        // Studio-only directory is strictly rejected
        let mut st_studio = AppState::default();
        st_studio.previous_player_version = Some("version-studio-999".to_string());
        assert!(RobloxUpdater::rollback_to_previous_player_version_in(
            &temp_versions,
            &mut cfg2,
            &mut st_studio,
            false,
        )
        .is_err());

        let _ = fs::remove_dir_all(&temp_versions);
    }

    #[test]
    fn test_streaming_zip_extract_and_temp_cleanup_on_error() {
        let dir = std::env::temp_dir().join(format!(
            "oxidestrap_updater_stream_zip_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let extract_dir = dir.join("extracted");
        fs::create_dir_all(&extract_dir).unwrap();

        let mut zip_bytes = Vec::new();
        {
            let mut w = zip::ZipWriter::new(Cursor::new(&mut zip_bytes));
            let opts = zip::write::SimpleFileOptions::default();
            w.start_file("sub/hello.txt", opts).unwrap();
            w.write_all(b"streaming_zip_ok").unwrap();
            w.finish().unwrap();
        }
        let mut buf = vec![0u8; PKG_STREAM_BUF_SIZE];

        // 1. Small known Content-Length path extracts without leaving temp files
        stream_download_and_extract_zip(
            Cursor::new(&zip_bytes),
            Some(zip_bytes.len() as u64),
            "small.zip",
            0,
            &dir,
            &extract_dir,
            &mut buf,
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(extract_dir.join("sub/hello.txt")).unwrap(),
            "streaming_zip_ok"
        );
        assert!(!dir.join(format!(".pkg_tmp_{}_0.zip", std::process::id())).exists());

        // 2. Unknown Content-Length streams through temp zip and cleans it up after extraction
        let extract_dir2 = dir.join("extracted2");
        fs::create_dir_all(&extract_dir2).unwrap();
        stream_download_and_extract_zip(
            Cursor::new(&zip_bytes),
            None,
            "streamed.zip",
            1,
            &dir,
            &extract_dir2,
            &mut buf,
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(extract_dir2.join("sub/hello.txt")).unwrap(),
            "streaming_zip_ok"
        );
        assert!(!dir.join(format!(".pkg_tmp_{}_1.zip", std::process::id())).exists());

        // 3. Corrupt zip returns Err AND deletes its temp zip via Drop guard
        let err = stream_download_and_extract_zip(
            Cursor::new(b"not a valid zip file"),
            None,
            "corrupt.zip",
            2,
            &dir,
            &extract_dir2,
            &mut buf,
        )
        .unwrap_err();
        assert!(err.contains("Zip error"));
        assert!(!dir.join(format!(".pkg_tmp_{}_2.zip", std::process::id())).exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_streaming_self_update_verification_and_staging_cleanup() {
        let dir = std::env::temp_dir().join(format!(
            "oxidestrap_updater_self_stream_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let target_exe = dir.join("OxideStrap.exe");
        let staging_path = dir.join("OxideStrap.exe.update_tmp_test");
        fs::write(&target_exe, b"MZ_OLD_EXE").unwrap();

        // Build valid 140 KB PE payload
        let mut pe = vec![0x33u8; 140 * 1024];
        pe[0] = b'M';
        pe[1] = b'Z';
        let pe_hash = OxideStrapUpdater::sha256_hex(&pe);

        // 1. Bad magic deletes staging file
        let mut bad_magic = vec![0x41u8; 140 * 1024];
        bad_magic[0] = b'<';
        assert!(OxideStrapUpdater::stream_and_verify_self_update_to_file(
            Cursor::new(&bad_magic),
            &staging_path,
            None,
            None,
            MAX_SELF_UPDATE_BYTES,
        )
        .is_err());
        assert!(!staging_path.exists());

        // 2. Wrong expected_size deletes staging file
        assert!(OxideStrapUpdater::stream_and_verify_self_update_to_file(
            Cursor::new(&pe),
            &staging_path,
            Some(999_999),
            Some(&pe_hash),
            MAX_SELF_UPDATE_BYTES,
        )
        .is_err());
        assert!(!staging_path.exists());

        // 3. Wrong SHA-256 deletes staging file
        assert!(OxideStrapUpdater::stream_and_verify_self_update_to_file(
            Cursor::new(&pe),
            &staging_path,
            Some(pe.len() as u64),
            Some(&"00".repeat(32)),
            MAX_SELF_UPDATE_BYTES,
        )
        .is_err());
        assert!(!staging_path.exists());

        // 4. Exceeding max_bytes deletes staging file
        assert!(OxideStrapUpdater::stream_and_verify_self_update_to_file(
            Cursor::new(&pe),
            &staging_path,
            None,
            None,
            100 * 1024,
        )
        .is_err());
        assert!(!staging_path.exists());

        // Target executable still untouched after all validation failures
        assert_eq!(fs::read(&target_exe).unwrap(), b"MZ_OLD_EXE");

        // 5. Valid stream verifies and rotates cleanly into target_exe
        let sz = OxideStrapUpdater::stream_and_verify_self_update_to_file(
            Cursor::new(&pe),
            &staging_path,
            Some(pe.len() as u64),
            Some(&pe_hash),
            MAX_SELF_UPDATE_BYTES,
        )
        .unwrap();
        assert_eq!(sz, pe.len() as u64);
        assert!(staging_path.is_file());
        OxideStrapUpdater::rotate_and_replace_executable_from_staged(&target_exe, &staging_path)
            .unwrap();
        assert_eq!(fs::read(&target_exe).unwrap(), pe);
        assert!(!staging_path.exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
