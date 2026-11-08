use std::fs::{self, File};
use std::io::{self, Cursor, Read};
use std::path::PathBuf;
use serde::Deserialize;
use zip::ZipArchive;
use crate::config::{AppState, Paths};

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
    pub is_latest_cached: bool,
}

impl RobloxUpdater {
    pub const API_URL: &'static str = "https://clientsettings.roblox.com/v2/client-version/WindowsPlayer";
    pub const CDN_BASE: &'static str = "https://setup.rbxcdn.com";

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
    /// Without a valid AppSettings.xml (e.g. if missing or 0 bytes), RobloxPlayerBeta.exe cannot locate content directories and immediately exits with error code 1.
    pub fn ensure_app_settings_xml(version_dir: &std::path::Path) -> std::io::Result<()> {
        let app_settings = version_dir.join("AppSettings.xml");
        let needs_write = if !app_settings.is_file() {
            true
        } else if let Ok(meta) = fs::metadata(&app_settings) {
            if meta.len() == 0 {
                true
            } else if let Ok(content) = fs::read_to_string(&app_settings) {
                !content.contains("<ContentFolder>") || !content.contains("<BaseUrl>")
            } else {
                true
            }
        } else {
            true
        };

        if needs_write {
            let xml = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<Settings>\r\n\t<ContentFolder>content</ContentFolder>\r\n\t<BaseUrl>http://www.roblox.com</BaseUrl>\r\n</Settings>\r\n";
            fs::write(app_settings, xml)?;
        }
        Ok(())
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
    pub fn fetch_package_list(version_hash: &str) -> Vec<String> {
        let manifest_url = format!("{}/{}-rbxPkgManifest.txt", Self::CDN_BASE, version_hash);
        let agent = crate::fastflags::catalog::DynamicFlagAggregator::create_agent()
            .unwrap_or_else(|_| ureq::agent());
        if let Ok(resp) = agent.get(&manifest_url)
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
        Self::PACKAGES.iter().map(|s| s.to_string()).collect()
    }

    /// Queries Roblox CDN for current client version
    pub fn fetch_latest_version() -> Result<ClientVersionResponse, String> {
        let agent = crate::fastflags::catalog::DynamicFlagAggregator::create_agent()
            .unwrap_or_else(|_| ureq::agent());
        let resp = agent.get(Self::API_URL)
            .set("User-Agent", "OxideStrap/1.0 (Windows NT 10.0; Win64; x64; RobloxBootstrapper)")
            .timeout(std::time::Duration::from_secs(8))
            .call()
            .map_err(|e| format!("Network request failed: {}", e))?;

        let parsed: ClientVersionResponse = resp
            .into_json()
            .map_err(|e| format!("Failed to parse version JSON: {}", e))?;

        Ok(parsed)
    }

    /// Returns all local directories containing a valid `RobloxPlayerBeta.exe` installation
    pub fn get_all_installed_version_dirs() -> Vec<PathBuf> {
        let mut candidate_dirs = vec![
            Paths::roblox_versions_dir(),
            Paths::bloxstrap_versions_dir(),
        ];

        if let Ok(pf86) = std::env::var("ProgramFiles(x86)") {
            candidate_dirs.push(PathBuf::from(pf86).join("Roblox").join("Versions"));
        }
        if let Ok(pf) = std::env::var("ProgramFiles") {
            candidate_dirs.push(PathBuf::from(pf).join("Roblox").join("Versions"));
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
            let is_latest_cached = state.cached_version_guid.as_deref() == Some(version_guid.as_str());

            versions.push(InstalledPlayerVersion {
                version_guid,
                path: dir,
                modified_secs,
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

    /// Fast local version lookup that prefers the freshest installed version directory
    pub fn get_installed_version_fast() -> Option<(String, PathBuf)> {
        if let Some((name, path)) = Self::find_local_installed_version() {
            return Some((name, path));
        }

        let state = AppState::load_raw();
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
        let mut candidate_dirs = vec![
            Paths::roblox_versions_dir(),
            Paths::bloxstrap_versions_dir(),
        ];

        if let Ok(pf86) = std::env::var("ProgramFiles(x86)") {
            candidate_dirs.push(PathBuf::from(pf86).join("Roblox").join("Versions"));
        }
        if let Ok(pf) = std::env::var("ProgramFiles") {
            candidate_dirs.push(PathBuf::from(pf).join("Roblox").join("Versions"));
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
            if state.cached_version_dir.as_ref() != Some(path) || state.cached_version_guid.as_ref() != Some(folder_name) {
                state.cached_version_dir = Some(path.clone());
                state.cached_version_guid = Some(folder_name.clone());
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

    /// Finds the freshest installed local Roblox Studio installation across LocalAppData, registry, and versions
    #[allow(dead_code)]
    pub fn find_local_studio() -> Option<RobloxStudioInfo> {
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

            let mut state = AppState::load_raw();
            if state.cached_studio_dir.as_ref() != Some(&version_dir)
                || state.cached_studio_exe.as_ref() != Some(&exe_path)
                || state.cached_studio_version.as_ref() != Some(&version_name)
            {
                state.cached_studio_dir = Some(version_dir.clone());
                state.cached_studio_exe = Some(exe_path.clone());
                state.cached_studio_version = Some(version_name.clone());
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
    pub fn download_and_install<F>(version_hash: &str, mut progress_cb: F) -> Result<PathBuf, String>
    where
        F: FnMut(f32, &str),
    {
        let target_dir = Paths::roblox_versions_dir().join(version_hash);
        fs::create_dir_all(&target_dir).map_err(|e| e.to_string())?;

        let package_list = Self::fetch_package_list(version_hash);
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

        progress_cb(0.15, "Downloading & extracting packages in parallel...");

        use rayon::prelude::*;
        let target_dir_ref = &target_dir;
        let agent = crate::fastflags::catalog::DynamicFlagAggregator::create_agent()
            .unwrap_or_else(|_| ureq::agent());
        let agent_ref = &agent;
        let results: Result<(), String> = package_list.par_iter().try_for_each(|pkg_name| {
            let url = format!("{}/{}-{}", Self::CDN_BASE, version_hash, pkg_name);
            let response = match agent_ref.get(&url)
                .timeout(std::time::Duration::from_secs(60))
                .call()
            {
                Ok(res) => res,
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
                        let alt_url = format!("{}/{}-{}", Self::CDN_BASE, version_hash, alt);
                        match agent_ref.get(&alt_url).timeout(std::time::Duration::from_secs(60)).call() {
                            Ok(res) => res,
                            Err(_) => return Ok(()),
                        }
                    } else {
                        return Ok(());
                    }
                }
            };

            let mut bytes = Vec::new();
            if let Err(e) = response.into_reader().read_to_end(&mut bytes) {
                return Err(format!("Failed to read {}: {}", pkg_name, e));
            }

            let cursor = Cursor::new(bytes);
            let mut archive = ZipArchive::new(cursor).map_err(|e| format!("Zip error in {}: {}", pkg_name, e))?;

            let sub_dir = Self::package_destination(pkg_name);
            let extract_root = if sub_dir.is_empty() {
                target_dir_ref.clone()
            } else {
                target_dir_ref.join(sub_dir)
            };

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
                    let mut outfile = File::create(&outpath).map_err(|e| e.to_string())?;
                    io::copy(&mut file, &mut outfile).map_err(|e| e.to_string())?;
                }
            }

            let _ = completed_counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok(())
        });

        results?;

        progress_cb(1.0, "Roblox installation completed!");
        let _ = Self::ensure_app_settings_xml(&target_dir);
        let mut state = AppState::load_raw();
        state.cached_version_dir = Some(target_dir.clone());
        state.cached_version_guid = Some(version_hash.to_string());
        state.last_notified_roblox_version = None;
        let _ = state.save();
        Ok(target_dir)
    }

    /// Fetches the latest build and installs all packages from setup.rbxcdn.com
    pub fn install_latest<F>(mut progress_cb: F) -> Result<(String, PathBuf), String>
    where
        F: FnMut(f32, &str),
    {
        progress_cb(0.05, "Connecting to Roblox CDN...");
        let remote = Self::fetch_latest_version()?;
        let guid = remote.client_version_upload.clone();
        progress_cb(0.10, &format!("Found latest build {}; preparing packages...", guid));
        let path = Self::download_and_install(&guid, |pct, msg| {
            let overall = 0.10 + pct * 0.90;
            progress_cb(overall, msg);
        })?;
        Ok((guid, path))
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
        let agent = crate::fastflags::catalog::DynamicFlagAggregator::create_agent()
            .unwrap_or_else(|_| ureq::agent());

        let try_url = |url: &str| -> Result<ClientVersionResponse, String> {
            let resp = agent
                .get(url)
                .set(
                    "User-Agent",
                    "OxideStrap/0.2.0 (Windows NT 10.0; Win64; x64; RobloxStudioBootstrapper)",
                )
                .timeout(std::time::Duration::from_secs(8))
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

            // 2. Register HKCU\Software\Classes\roblox-studio\shell\open\command to the installed RobloxStudioBeta.exe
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

        let cb_mutex = std::sync::Mutex::new(&mut progress_cb);

        use rayon::prelude::*;
        let target_dir_ref = &target_dir;
        let agent = crate::fastflags::catalog::DynamicFlagAggregator::create_agent()
            .unwrap_or_else(|_| ureq::agent());
        let agent_ref = &agent;
        let cb_ref = &cb_mutex;
        let counter_ref = &completed_counter;

        let results: Result<(), String> = package_list.par_iter().try_for_each(|pkg_name| {
            let url = format!("{}/{}-{}", Self::CDN_BASE, version_hash, pkg_name);
            let response = match agent_ref
                .get(&url)
                .timeout(std::time::Duration::from_secs(90))
                .call()
            {
                Ok(res) => res,
                Err(e) => {
                    if pkg_name == "RobloxStudio.zip" {
                        return Err(format!("Failed to download core {}: {}", pkg_name, e));
                    }
                    return Ok(());
                }
            };

            let mut bytes = Vec::new();
            if let Err(e) = response.into_reader().read_to_end(&mut bytes) {
                return Err(format!("Failed to read Studio package {}: {}", pkg_name, e));
            }

            let cursor = Cursor::new(bytes);
            let mut archive = ZipArchive::new(cursor)
                .map_err(|e| format!("Zip error in Studio package {}: {}", pkg_name, e))?;

            let sub_dir = Self::package_destination(pkg_name);
            let extract_root = if sub_dir.is_empty() {
                target_dir_ref.clone()
            } else {
                target_dir_ref.join(sub_dir)
            };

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
                    let mut outfile = File::create(&outpath).map_err(|e| e.to_string())?;
                    io::copy(&mut file, &mut outfile).map_err(|e| e.to_string())?;
                }
            }

            let done = counter_ref.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            if let Ok(mut cb_guard) = cb_ref.try_lock() {
                let pct = 0.12 + 0.85 * (done as f32 / total_pkgs as f32);
                (**cb_guard)(
                    pct.clamp(0.12, 0.98),
                    &format!("Extracted Studio package ({}/{}) - {}", done, total_pkgs, pkg_name),
                );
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
}

impl OxideStrapUpdater {
    pub const CURRENT_VERSION: &'static str = "v0.2.0";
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

    /// Queries GitHub Releases API (`https://api.github.com/repos/{owner}/{repo}/releases/latest`),
    /// with automatic fallback to `/releases?per_page=5` so Early Access / Pre-release builds work seamlessly.
    pub fn check_for_updates_for_repo(repo_input: &str) -> Result<OxideStrapReleaseInfo, String> {
        let slug = Self::normalize_repo_slug(repo_input);
        let api_url = Self::api_latest_url_for_repo(&slug);
        let fallback_releases_url = Self::releases_url_for_repo(&slug);

        #[derive(Deserialize)]
        struct GitHubAsset {
            name: String,
            browser_download_url: String,
        }
        #[derive(Deserialize)]
        struct GitHubRelease {
            tag_name: String,
            html_url: Option<String>,
            #[serde(default)]
            draft: bool,
            #[serde(default)]
            assets: Vec<GitHubAsset>,
        }

        let build_info = |release: GitHubRelease, fallback_url: String| -> OxideStrapReleaseInfo {
            let is_newer = Self::is_newer_version(&release.tag_name, Self::CURRENT_VERSION);
            let html_url = release.html_url.unwrap_or(fallback_url);
            let asset_pairs: Vec<(String, String)> = release
                .assets
                .into_iter()
                .map(|a| (a.name, a.browser_download_url))
                .collect();
            let best_asset = Self::select_best_exe_asset(&asset_pairs);

            OxideStrapReleaseInfo {
                tag_name: release.tag_name,
                html_url,
                is_newer,
                asset_name: best_asset.as_ref().map(|(n, _)| n.clone()),
                download_url: best_asset.map(|(_, u)| u),
            }
        };

        let agent = crate::fastflags::catalog::DynamicFlagAggregator::create_agent()
            .unwrap_or_else(|_| ureq::agent());
        let resp = agent
            .get(&api_url)
            .set("User-Agent", "OxideStrap-Launcher/0.2.0 (Windows NT 10.0; Win64; x64; EarlyTesting; OxideStrapUpdater)")
            .set("Accept", "application/vnd.github.v3+json")
            .timeout(std::time::Duration::from_secs(6))
            .call();

        match resp {
            Ok(response) => {
                let release: GitHubRelease = response
                    .into_json()
                    .map_err(|e| format!("Failed to parse GitHub release JSON: {}", e))?;
                Ok(build_info(release, fallback_releases_url))
            }
            Err(ureq::Error::Status(404, _)) => {
                // GitHub's `/releases/latest` returns 404 when all releases are Early Access Pre-releases.
                // Fall back to `/releases?per_page=5` and select the newest non-draft release.
                let list_url = format!("https://api.github.com/repos/{}/releases?per_page=5", slug);
                if let Ok(list_resp) = agent
                    .get(&list_url)
                    .set("User-Agent", "OxideStrap-Launcher/0.2.0 (Windows NT 10.0; Win64; x64; EarlyTesting; OxideStrapUpdater)")
                    .set("Accept", "application/vnd.github.v3+json")
                    .timeout(std::time::Duration::from_secs(6))
                    .call()
                {
                    if let Ok(releases) = list_resp.into_json::<Vec<GitHubRelease>>() {
                        if let Some(newest) = releases.into_iter().find(|r| !r.draft) {
                            return Ok(build_info(newest, fallback_releases_url));
                        }
                    }
                }

                Ok(OxideStrapReleaseInfo {
                    tag_name: Self::CURRENT_VERSION.to_string(),
                    html_url: fallback_releases_url,
                    is_newer: false,
                    asset_name: None,
                    download_url: None,
                })
            }
            Err(ureq::Error::Status(403, _)) => {
                Err("GitHub API rate limit reached. Please check releases directly.".to_string())
            }
            Err(ureq::Error::Status(429, _)) => {
                Err("GitHub API rate limit reached (429). Please check releases directly.".to_string())
            }
            Err(e) => Err(format!("Network request failed: {}", e)),
        }
    }

    /// Downloads a new OxideStrap release `.exe` from GitHub Releases, validates its Windows PE `MZ` header,
    /// and atomically replaces the running executable in-place using NTFS rename (`OxideStrap.exe` -> `OxideStrap.exe.old`).
    pub fn download_and_apply_self_update(download_url: &str) -> Result<PathBuf, String> {
        if !download_url.starts_with("https://github.com/")
            && !download_url.starts_with("https://objects.githubusercontent.com/")
            && !download_url.starts_with("https://release-assets.githubusercontent.com/")
        {
            return Err("Rejected self-update URL: must originate from official GitHub Releases HTTPS domain.".to_string());
        }

        let agent = crate::fastflags::catalog::DynamicFlagAggregator::create_agent()
            .unwrap_or_else(|_| ureq::agent());
        let resp = agent
            .get(download_url)
            .set("User-Agent", "OxideStrap-Launcher/0.2.0 (Windows; EarlyTesting; SelfUpdater)")
            .timeout(std::time::Duration::from_secs(45))
            .call()
            .map_err(|e| format!("Failed to download release binary: {}", e))?;

        let mut bytes = Vec::with_capacity(4 * 1024 * 1024);
        resp.into_reader()
            .take(64 * 1024 * 1024)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("Interrupted while downloading update: {}", e))?;

        Self::validate_pe_executable_bytes(&bytes)?;

        let current_exe = std::env::current_exe()
            .map_err(|e| format!("Failed to locate running OxideStrap executable: {}", e))?;
        Self::rotate_and_replace_executable(&current_exe, &bytes)?;

        // Also keep %LocalAppData%\OxideStrap\OxideStrap.exe synchronized if running from another folder
        let installed_exe = Paths::oxidestrap_dir().join("OxideStrap.exe");
        if installed_exe != current_exe {
            if let Some(parent) = installed_exe.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = Self::rotate_and_replace_executable(&installed_exe, &bytes);
        }

        Ok(current_exe)
    }

    /// Atomically rotates an executable on Windows (`target_exe` -> `target_exe.old` or a free `.old.<n>` slot
    /// if `.old` is locked by a running `--watch` background process) and places `new_bytes` at `target_exe`.
    pub fn rotate_and_replace_executable(target_exe: &std::path::Path, new_bytes: &[u8]) -> Result<(), String> {
        let parent_dir = target_exe
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."));

        // Opportunistically clean up any old unlocked `.exe.old*` files from earlier updates
        if let Ok(entries) = fs::read_dir(parent_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.contains(".exe.old") || name.ends_with(".exe.update_tmp") {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }

        let staging_path = target_exe.with_extension(format!("exe.update_tmp_{}", std::process::id()));
        fs::write(&staging_path, new_bytes)
            .map_err(|e| format!("Failed to stage downloaded executable: {}", e))?;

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
                let _ = fs::remove_file(&staging_path);
                format!("Failed to rotate running executable for self-update: {}", e)
            })?;
        }

        if let Err(e) = fs::rename(&staging_path, target_exe) {
            let _ = fs::rename(&chosen_backup, target_exe);
            let _ = fs::remove_file(&staging_path);
            return Err(format!("Failed to finalize updated executable: {}", e));
        }

        let _ = fs::remove_file(&chosen_backup);
        Ok(())
    }

    /// Verifies that downloaded bytes represent a genuine Windows PE executable (`MZ` header and realistic size)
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

    #[test]
    fn test_local_version_detection() {
        let version = RobloxUpdater::find_local_installed_version();
        if let Some((name, path)) = version {
            assert!(path.join("RobloxPlayerBeta.exe").is_file());
            assert!(!name.is_empty());
        }
    }

    #[test]
    fn test_fetch_latest_version() {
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
        let temp_dir = std::env::temp_dir().join(format!("test_studio_isolated_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);
        let fake_studio_exe = temp_dir.join("RobloxStudioBeta.exe");
        fs::write(&fake_studio_exe, b"MZfake_studio").unwrap();

        Paths::set_test_roblox_studio_dir(Some(temp_dir.clone()));

        let studio_opt = RobloxUpdater::find_local_studio();
        assert!(studio_opt.is_some(), "Studio must be discovered in test directory");
        let studio = studio_opt.unwrap();
        assert_eq!(studio.version_dir, temp_dir);
        assert_eq!(studio.exe_path, fake_studio_exe);
        assert!(temp_dir.join("AppSettings.xml").is_file(), "AppSettings.xml must be ensured");

        Paths::set_test_roblox_studio_dir(None);
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_find_local_studio_system_live() {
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
}
