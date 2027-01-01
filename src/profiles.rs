use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::config::{
    atomic_write_file, AppConfig, AppState, AutoProfileRestoreState, ConfigFileLock, FontTheme,
    LightingTech, MsaaLevel, NetworkPredictionMode, Paths, PhysicsSendRate, RenderingApi,
    SoundTheme, TextureQuality, UNLIMITED_FPS,
};

/// Built-in 1-click profile presets that adjust quality, FPS, and power posture cleanly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuiltInPreset {
    BalancedDefault,
    CompetitiveFps,
    MaxGraphics,
    AfkLowPower,
}

impl BuiltInPreset {
    pub fn display_name(&self) -> &'static str {
        match self {
            BuiltInPreset::BalancedDefault => "Balanced",
            BuiltInPreset::CompetitiveFps => "Competitive FPS",
            BuiltInPreset::MaxGraphics => "Max Graphics",
            BuiltInPreset::AfkLowPower => "AFK / Low Power",
        }
    }

    /// Applies the preset onto `config` while preserving host-specific paths, pins, and repo metadata.
    pub fn apply_to_config(&self, config: &mut AppConfig) -> &'static str {
        match self {
            BuiltInPreset::BalancedDefault => {
                config.target_fps = 240;
                config.rendering_api = RenderingApi::Direct3D11;
                config.lighting_technology = LightingTech::Default;
                config.texture_quality = TextureQuality::Default;
                config.msaa_antialiasing = MsaaLevel::Default;
                config.disable_post_fx = false;
                config.disable_terrain_grass = false;
                config.high_priority_process = true;
                config.high_res_timer_enabled = true;
                config.physics_send_rate = PhysicsSendRate::Default;
                config.network_prediction_mode = NetworkPredictionMode::Default;
                config.high_throughput_packets = false;
                config.active_network_boost = None;
                config.active_profile_name = Some(self.display_name().to_string());
                "Applied Balanced preset (240 FPS, D3D11, Default graphics)."
            }
            BuiltInPreset::CompetitiveFps => {
                config.target_fps = UNLIMITED_FPS;
                config.rendering_api = RenderingApi::Direct3D11;
                config.lighting_technology = LightingTech::Voxel;
                config.texture_quality = TextureQuality::Low;
                config.msaa_antialiasing = MsaaLevel::Off;
                config.disable_post_fx = true;
                config.disable_terrain_grass = true;
                config.high_priority_process = true;
                config.high_res_timer_enabled = true;
                config.physics_send_rate = PhysicsSendRate::Hz60;
                config.network_prediction_mode = NetworkPredictionMode::LowLatency;
                config.high_throughput_packets = true;
                config.active_profile_name = Some(self.display_name().to_string());
                "Applied Competitive FPS preset (Uncapped FPS, Voxel, Low textures, No PostFX/Grass)."
            }
            BuiltInPreset::MaxGraphics => {
                config.target_fps = 144;
                config.rendering_api = RenderingApi::Direct3D11;
                config.lighting_technology = LightingTech::FutureIsBright;
                config.texture_quality = TextureQuality::High;
                config.msaa_antialiasing = MsaaLevel::X4;
                config.disable_post_fx = false;
                config.disable_terrain_grass = false;
                config.high_priority_process = true;
                config.high_res_timer_enabled = true;
                config.physics_send_rate = PhysicsSendRate::Default;
                config.network_prediction_mode = NetworkPredictionMode::Default;
                config.high_throughput_packets = true;
                config.active_profile_name = Some(self.display_name().to_string());
                "Applied Max Graphics preset (Future Is Bright, 4x MSAA, High textures, 144 FPS)."
            }
            BuiltInPreset::AfkLowPower => {
                config.target_fps = 30;
                config.rendering_api = RenderingApi::Direct3D11;
                config.lighting_technology = LightingTech::Voxel;
                config.texture_quality = TextureQuality::Low;
                config.msaa_antialiasing = MsaaLevel::Off;
                config.disable_post_fx = true;
                config.disable_terrain_grass = true;
                config.high_priority_process = false;
                config.high_res_timer_enabled = false;
                config.physics_send_rate = PhysicsSendRate::Default;
                config.network_prediction_mode = NetworkPredictionMode::Default;
                config.high_throughput_packets = false;
                config.active_profile_name = Some(self.display_name().to_string());
                "Applied AFK / Low Power preset (30 FPS cap, minimal GPU load, standard priority)."
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BloxstrapDetection {
    pub settings_path: Option<PathBuf>,
    pub client_settings_path: Option<PathBuf>,
    pub mods_dir: Option<PathBuf>,
    pub mod_file_count: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BloxstrapImportReport {
    pub imported_flags_count: usize,
    pub imported_mods_count: usize,
    pub notes: Vec<String>,
}

pub struct ProfileManager;

impl ProfileManager {
    /// Sanitizes a profile name into a safe single-segment filename stem (max 200 chars,
    /// blocking Windows reserved device names like `CON`, `NUL`, `NUL.txt`, `COM1..9`, `LPT1..9`).
    pub fn sanitize_profile_name(raw: &str) -> Option<String> {
        let trimmed_raw = raw.trim();
        if trimmed_raw.is_empty()
            || crate::backup::BackupManager::is_windows_reserved_name(trimmed_raw)
        {
            return None;
        }
        let mut out = String::new();
        let mut prev_sep = false;
        for ch in trimmed_raw.chars() {
            if ch.is_ascii_alphanumeric() {
                out.push(ch);
                prev_sep = false;
            } else if (ch == ' ' || ch == '-' || ch == '_') && !out.is_empty() && !prev_sep {
                out.push(if ch == ' ' { '_' } else { ch });
                prev_sep = true;
            }
            if out.len() >= 200 {
                break;
            }
        }
        let cleaned = out.trim_matches(|c| c == '_' || c == '-').to_string();
        if cleaned.is_empty()
            || crate::backup::BackupManager::is_windows_reserved_name(&cleaned)
        {
            None
        } else {
            Some(cleaned)
        }
    }

    pub fn list_profiles() -> Vec<String> {
        Self::list_profiles_in(&Paths::profiles_dir())
    }

    pub fn list_profiles_in(dir: &Path) -> Vec<String> {
        let mut names = Vec::new();
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file()
                    && path
                        .extension()
                        .and_then(|e| e.to_str())
                        .map_or(false, |e| e.eq_ignore_ascii_case("json"))
                {
                    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                        if !stem.trim().is_empty() {
                            names.push(stem.to_string());
                        }
                    }
                }
            }
        }
        names.sort_by_key(|a| a.to_ascii_lowercase());
        names
    }

    pub fn save_profile(name: &str, config: &AppConfig) -> Result<PathBuf, String> {
        Self::save_profile_in(&Paths::profiles_dir(), name, config)
    }

    pub fn save_profile_in(dir: &Path, name: &str, config: &AppConfig) -> Result<PathBuf, String> {
        let sanitized = Self::sanitize_profile_name(name)
            .ok_or_else(|| "Enter a valid profile name using letters or numbers.".to_string())?;
        fs::create_dir_all(dir).map_err(|e| format!("Failed to create profiles directory: {}", e))?;

        let mut snapshot = config.clone();
        snapshot.active_profile_name = Some(sanitized.clone());
        let json = serde_json::to_string_pretty(&snapshot)
            .map_err(|e| format!("Failed to serialize profile: {}", e))?;

        let path = dir.join(format!("{}.json", sanitized));
        atomic_write_file(&path, &json)
            .map_err(|e| format!("Failed to save profile {}: {}", sanitized, e))?;
        Ok(path)
    }

    pub fn load_profile(name: &str, current: &AppConfig) -> Result<AppConfig, String> {
        Self::load_profile_from(&Paths::profiles_dir(), name, current)
    }

    pub fn load_profile_from(
        dir: &Path,
        name: &str,
        current: &AppConfig,
    ) -> Result<AppConfig, String> {
        let sanitized = Self::sanitize_profile_name(name)
            .ok_or_else(|| "Invalid profile name.".to_string())?;
        let path = dir.join(format!("{}.json", sanitized));
        let mut loaded = Self::import_config_from_path(&path, current)?;
        loaded.active_profile_name = Some(sanitized);
        loaded.place_profile_rules = current.place_profile_rules.clone();
        Ok(loaded)
    }

    pub fn delete_profile(name: &str) -> Result<(), String> {
        Self::delete_profile_in(&Paths::profiles_dir(), name)
    }

    pub fn delete_profile_in(dir: &Path, name: &str) -> Result<(), String> {
        let sanitized = Self::sanitize_profile_name(name)
            .ok_or_else(|| "Invalid profile name.".to_string())?;
        let path = dir.join(format!("{}.json", sanitized));
        if path.is_file() {
            fs::remove_file(&path)
                .map_err(|e| format!("Failed to delete profile {}: {}", sanitized, e))?;
        }
        Ok(())
    }

    pub fn export_config_to_path(config: &AppConfig, path: &Path) -> Result<(), String> {
        let json = serde_json::to_string_pretty(config)
            .map_err(|e| format!("Failed to serialize configuration: {}", e))?;
        atomic_write_file(path, &json)
            .map_err(|e| format!("Failed to write export file {:?}: {}", path, e))
    }

    fn is_unsafe_imported_path(raw: &str) -> bool {
        let t = raw.trim();
        if t.is_empty() {
            return false;
        }
        if t.contains('\0')
            || t.starts_with("\\\\")
            || t.starts_with("//")
            || t.starts_with('\\')
            || t.starts_with('/')
        {
            return true;
        }
        let bytes = t.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            // Reject drive-relative ("C:foo") and secondary NTFS ADS colons
            if bytes.len() < 3 || (bytes[2] != b'\\' && bytes[2] != b'/') || t[2..].contains(':') {
                return true;
            }
        } else if t.contains(':') {
            return true;
        }
        if t.split(|c| c == '/' || c == '\\')
            .any(|seg| seg.trim() == "..")
            || Path::new(t)
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return true;
        }
        false
    }

    fn sanitize_imported_paths(cfg: &mut AppConfig) {
        if cfg
            .custom_font_path
            .as_deref()
            .map_or(false, Self::is_unsafe_imported_path)
        {
            cfg.custom_font_path = None;
        }
        if cfg
            .custom_sound_path
            .as_deref()
            .map_or(false, Self::is_unsafe_imported_path)
        {
            cfg.custom_sound_path = None;
        }
        if cfg
            .custom_cursor_path
            .as_deref()
            .map_or(false, Self::is_unsafe_imported_path)
        {
            cfg.custom_cursor_path = None;
        }
        for ct in &mut cfg.custom_themes {
            if ct
                .background_media
                .as_deref()
                .map_or(false, Self::is_unsafe_imported_path)
            {
                ct.background_media = None;
            }
        }
        for cct in &mut cfg.custom_cursor_themes {
            for role in crate::config::CursorRole::ALL {
                let slot = cct.slot_mut(role);
                if slot
                    .path
                    .as_deref()
                    .map_or(false, Self::is_unsafe_imported_path)
                {
                    slot.path = None;
                }
            }
        }
    }

    pub fn import_config_from_path(path: &Path, current: &AppConfig) -> Result<AppConfig, String> {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("Failed to read config file {:?}: {}", path, e))?;
        let mut imported: AppConfig = serde_json::from_str(&raw)
            .map_err(|e| format!("Invalid OxideStrap JSON configuration: {}", e))?;

        // Unconditionally preserve host-bound supply-chain & identity metadata
        imported.github_repo = current.github_repo.clone();
        imported.discord_client_id = current.discord_client_id.clone();
        imported.donation_url = current.donation_url.clone();

        // Strip UNC (NTLMv2 leak), drive-relative, ADS, and path traversal asset paths
        Self::sanitize_imported_paths(&mut imported);

        if imported.pinned_player_version.is_none() {
            imported.pinned_player_version = current.pinned_player_version.clone();
        }
        if imported.place_profile_rules.is_empty() && !current.place_profile_rules.is_empty() {
            imported.place_profile_rules = current.place_profile_rules.clone();
        }
        // Preserve the host user's display language settings so loading/importing profiles
        // never unexpectedly resets UI language or Windows language auto-sync.
        imported.auto_sync_windows_language = current.auto_sync_windows_language;
        imported.ui_language = current.ui_language;
        // Preserve the host user's crash reporting privacy choices so importing/loading a
        // friend's profile never overrides local crash capture or auto-send opt-out.
        imported.enable_crash_reports = current.enable_crash_reports;
        imported.auto_send_crash_reports = current.auto_send_crash_reports;
        imported.auto_send_crash_reports_migrated_v2 = current.auto_send_crash_reports_migrated_v2;
        Ok(imported)
    }

    fn parse_place_id_token(token: &str) -> Option<u64> {
        let trimmed = token.trim();
        if trimmed.is_empty() {
            return None;
        }
        if trimmed.chars().all(|c| c.is_ascii_digit()) {
            return trimmed.parse::<u64>().ok().filter(|&id| id > 0);
        }
        if let Some(idx) = trimmed.to_ascii_lowercase().find("/games/") {
            let rest = &trimmed[idx + "/games/".len()..];
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(id) = digits.parse::<u64>() {
                if id > 0 {
                    return Some(id);
                }
            }
        }
        crate::launcher::protocol::LaunchParams::extract_place_id(trimmed)
    }

    #[allow(dead_code)]
    pub fn bind_place_profile(
        config: &mut AppConfig,
        place_id: u64,
        profile_name: &str,
    ) -> Result<String, String> {
        Self::bind_place_profile_in(&Paths::profiles_dir(), config, place_id, profile_name)
    }

    #[allow(dead_code)]
    pub fn bind_place_profile_in(
        profiles_dir: &Path,
        config: &mut AppConfig,
        place_id: u64,
        profile_name: &str,
    ) -> Result<String, String> {
        if place_id == 0 {
            return Err("Place ID must be a positive number.".to_string());
        }
        let sanitized = Self::sanitize_profile_name(profile_name)
            .ok_or_else(|| "Select a valid saved profile first.".to_string())?;
        let existing = Self::list_profiles_in(profiles_dir);
        let canonical = existing
            .into_iter()
            .find(|p| p.eq_ignore_ascii_case(&sanitized))
            .ok_or_else(|| format!("Saved profile '{}' does not exist.", sanitized))?;
        config.place_profile_rules.insert(place_id, canonical.clone());
        Ok(canonical)
    }

    pub fn bind_place_profiles_batch(
        config: &mut AppConfig,
        raw_input: &str,
        profile_name: &str,
    ) -> Result<Vec<u64>, String> {
        Self::bind_place_profiles_batch_in(&Paths::profiles_dir(), config, raw_input, profile_name)
    }

    pub fn bind_place_profiles_batch_in(
        profiles_dir: &Path,
        config: &mut AppConfig,
        raw_input: &str,
        profile_name: &str,
    ) -> Result<Vec<u64>, String> {
        let sanitized = Self::sanitize_profile_name(profile_name)
            .ok_or_else(|| "Select a valid saved profile first.".to_string())?;
        let existing = Self::list_profiles_in(profiles_dir);
        let canonical = existing
            .into_iter()
            .find(|p| p.eq_ignore_ascii_case(&sanitized))
            .ok_or_else(|| format!("Saved profile '{}' does not exist.", sanitized))?;

        let tokens: Vec<&str> = raw_input
            .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if tokens.is_empty() {
            return Err("Enter one or more numeric Place IDs or roblox.com/games/... URLs.".to_string());
        }

        let mut parsed_ids = Vec::new();
        for tok in tokens {
            let pid = Self::parse_place_id_token(tok).ok_or_else(|| {
                format!(
                    "Invalid Place ID '{}'. Use positive numbers (e.g. 286090429) or roblox.com/games/... URLs.",
                    tok
                )
            })?;
            if !parsed_ids.contains(&pid) {
                parsed_ids.push(pid);
            }
        }

        for &pid in &parsed_ids {
            config.place_profile_rules.insert(pid, canonical.clone());
        }
        Ok(parsed_ids)
    }

    pub fn unbind_place_profile(config: &mut AppConfig, place_id: u64) -> bool {
        config.place_profile_rules.remove(&place_id).is_some()
    }

    pub fn prune_rules_for_deleted_profile(config: &mut AppConfig, profile_name: &str) -> usize {
        let target = Self::sanitize_profile_name(profile_name)
            .unwrap_or_else(|| profile_name.trim().to_string());
        if target.is_empty() {
            return 0;
        }
        let before = config.place_profile_rules.len();
        config
            .place_profile_rules
            .retain(|_, v| !v.eq_ignore_ascii_case(&target));
        before.saturating_sub(config.place_profile_rules.len())
    }

    pub fn resolve_place_profile(
        config: &AppConfig,
        place_id: Option<u64>,
        is_studio: bool,
        safe_mode: bool,
    ) -> Option<String> {
        if is_studio || safe_mode {
            return None;
        }
        place_id.and_then(|pid| config.place_profile_rules.get(&pid).cloned())
    }

    #[cfg(windows)]
    fn pid_matches_exe_names(pid: u32, expected_exes: &[&str]) -> bool {
        use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Threading::{
            GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        const STILL_ACTIVE: u32 = 259;

        #[link(name = "kernel32")]
        extern "system" {
            fn QueryFullProcessImageNameW(
                hProcess: HANDLE,
                dwFlags: u32,
                lpExeName: *mut u16,
                lpdwSize: *mut u32,
            ) -> i32;
        }

        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() || handle == INVALID_HANDLE_VALUE {
                return false;
            }
            let mut exit_code: u32 = 0;
            let alive =
                GetExitCodeProcess(handle, &mut exit_code) != 0 && exit_code == STILL_ACTIVE;
            if !alive {
                CloseHandle(handle);
                return false;
            }
            let mut buf = [0u16; 512];
            let mut size = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size) != 0
                && size > 0;
            CloseHandle(handle);
            if !ok {
                return false;
            }
            let full = String::from_utf16_lossy(&buf[..size as usize]);
            let base = full.rsplit('\\').next().unwrap_or(&full);
            expected_exes.iter().any(|e| base.eq_ignore_ascii_case(e))
        }
    }

    fn is_pid_alive_for_auto_profile(pid: u32) -> bool {
        if pid == 0 {
            return false;
        }
        if crate::launcher::process::is_test_safety_guard_active() {
            return crate::launcher::process::find_roblox_pids().contains(&pid);
        }
        #[cfg(windows)]
        {
            Self::pid_matches_exe_names(pid, &["RobloxPlayerBeta.exe"])
        }
        #[cfg(not(windows))]
        {
            crate::rpc::discord::DiscordRpc::is_process_running(pid)
        }
    }

    fn is_launcher_pid_alive(pid: u32) -> bool {
        if pid == 0 {
            return false;
        }
        if pid == std::process::id() {
            return true;
        }
        #[cfg(windows)]
        {
            Self::pid_matches_exe_names(pid, &["OxideStrap.exe", "OxideStrap-Installer.exe"])
        }
        #[cfg(not(windows))]
        {
            crate::rpc::discord::DiscordRpc::is_process_running(pid)
        }
    }

    /// Preserves non-profile UI/window/theme/language/protocol/rules mutations made while an
    /// auto-profile was active so restoring `original_config` never reverts user UI edits.
    fn merge_host_ui_prefs_into_restored(restored: &mut AppConfig, disk_cfg: &AppConfig) {
        restored.place_profile_rules = disk_cfg.place_profile_rules.clone();
        restored.window_x = disk_cfg.window_x;
        restored.window_y = disk_cfg.window_y;
        restored.window_width = disk_cfg.window_width;
        restored.window_height = disk_cfg.window_height;
        restored.startup_tab = disk_cfg.startup_tab;
        restored.last_active_tab = disk_cfg.last_active_tab.clone();
        restored.ui_scale = disk_cfg.ui_scale;
        restored.compact_density = disk_cfg.compact_density;
        restored.window_layout = disk_cfg.window_layout;
        restored.subtle_bg_pattern = disk_cfg.subtle_bg_pattern;
        restored.ui_theme = disk_cfg.ui_theme;
        restored.theme_ambient_effects = disk_cfg.theme_ambient_effects;
        restored.custom_themes = disk_cfg.custom_themes.clone();
        restored.active_custom_theme_id = disk_cfg.active_custom_theme_id.clone();
        restored.auto_sync_windows_language = disk_cfg.auto_sync_windows_language;
        restored.ui_language = disk_cfg.ui_language;
        restored.register_player_protocol = disk_cfg.register_player_protocol;
        restored.register_studio_protocol = disk_cfg.register_studio_protocol;
        restored.splash_auto_launch_after_update = disk_cfg.splash_auto_launch_after_update;
        restored.skip_splash_when_up_to_date = disk_cfg.skip_splash_when_up_to_date;
        restored.enable_crash_reports = disk_cfg.enable_crash_reports;
        restored.auto_send_crash_reports = disk_cfg.auto_send_crash_reports;
        restored.auto_send_crash_reports_migrated_v2 = disk_cfg.auto_send_crash_reports_migrated_v2;
    }

    /// Restores the saved default configuration if an auto-profile restore snapshot exists
    /// and all tracked Roblox Player PIDs and pending launcher PIDs have exited.
    pub fn reconcile_auto_profile_restore_if_idle() -> bool {
        if !AppState::state_file_may_have_auto_profile_restore() {
            return false;
        }
        let restored_cfg: Option<AppConfig> = {
            let _lock = ConfigFileLock::acquire();
            let mut state = AppState::load_raw_unlocked();
            let Some(mut restore) = state.auto_profile_restore.take() else {
                return false;
            };
            restore
                .active_pids
                .retain(|&pid| Self::is_pid_alive_for_auto_profile(pid));
            restore
                .pending_launcher_pids
                .retain(|&pid| Self::is_launcher_pid_alive(pid));
            if restore.active_pids.is_empty() && restore.pending_launcher_pids.is_empty() {
                let disk_cfg = AppConfig::load_unlocked();
                let mut restored = restore.original_config;
                Self::merge_host_ui_prefs_into_restored(&mut restored, &disk_cfg);
                let _ = restored.save_unlocked();
                let _ = state.save_unlocked();
                Some(restored)
            } else {
                state.auto_profile_restore = Some(restore);
                let _ = state.save_unlocked();
                None
            }
        };

        if let Some(restored) = restored_cfg {
            crate::fastflags::manager::FastFlagManager::apply_profile_to_installed_player(
                &restored,
            );
            if !crate::launcher::process::is_roblox_running() {
                let _ = crate::fastflags::manager::FastFlagManager::update_global_basic_settings_for_target_xml_only(
                    restored.target_fps,
                    false,
                );
            }
            return true;
        }
        false
    }

    /// Resolves and applies any `PlaceId` Auto-Profile rule for an upcoming Roblox Player launch.
    /// Returns `true` if a bound profile was applied and snapshotted in `AppState::auto_profile_restore`.
    pub fn apply_place_profile_for_launch(
        config: &mut AppConfig,
        place_id: Option<u64>,
        is_studio: bool,
        safe_mode: bool,
    ) -> bool {
        if is_studio || safe_mode {
            return false;
        }
        let _lock = ConfigFileLock::acquire();
        let disk_cfg = if Paths::config_file().is_file() {
            AppConfig::load_unlocked()
        } else {
            config.clone()
        };
        let mut state = AppState::load_raw_unlocked();

        if let Some(mut restore) = state.auto_profile_restore.take() {
            restore
                .active_pids
                .retain(|&pid| Self::is_pid_alive_for_auto_profile(pid));
            restore
                .pending_launcher_pids
                .retain(|&pid| Self::is_launcher_pid_alive(pid));
            if restore.active_pids.is_empty() && restore.pending_launcher_pids.is_empty() {
                let mut restored = restore.original_config;
                Self::merge_host_ui_prefs_into_restored(&mut restored, &disk_cfg);
                *config = restored;
                let _ = config.save_unlocked();
                let _ = state.save_unlocked();
            } else {
                config.place_profile_rules = disk_cfg.place_profile_rules.clone();
                state.auto_profile_restore = Some(restore);
            }
        } else {
            *config = disk_cfg.clone();
        }

        if let Some(profile_name) = Self::resolve_place_profile(config, place_id, is_studio, safe_mode) {
            let true_default = state
                .auto_profile_restore
                .as_ref()
                .map(|r| {
                    let mut orig = r.original_config.clone();
                    Self::merge_host_ui_prefs_into_restored(&mut orig, &disk_cfg);
                    orig
                })
                .unwrap_or_else(|| config.clone());
            match Self::load_profile(&profile_name, &true_default) {
                Ok(mut bound_cfg) => {
                    Self::merge_host_ui_prefs_into_restored(&mut bound_cfg, &true_default);
                    let active_pids = state
                        .auto_profile_restore
                        .as_ref()
                        .map(|r| r.active_pids.clone())
                        .unwrap_or_default();
                    let mut pending_launcher_pids = state
                        .auto_profile_restore
                        .as_ref()
                        .map(|r| r.pending_launcher_pids.clone())
                        .unwrap_or_default();
                    let launcher_pid = std::process::id();
                    if !pending_launcher_pids.contains(&launcher_pid) {
                        pending_launcher_pids.push(launcher_pid);
                    }
                    state.auto_profile_restore = Some(AutoProfileRestoreState {
                        original_config: true_default,
                        active_pids,
                        pending_launcher_pids,
                        last_applied_profile: Some(profile_name),
                    });
                    let _ = state.save_unlocked();
                    let _ = bound_cfg.save_unlocked();
                    *config = bound_cfg;
                    return true;
                }
                Err(e) => {
                    eprintln!(
                        "[OxideStrap] Auto-profile '{}' could not be loaded ({}); continuing with default config.",
                        profile_name, e
                    );
                    if let Some(ref restore) = state.auto_profile_restore {
                        let mut fallback = restore.original_config.clone();
                        Self::merge_host_ui_prefs_into_restored(&mut fallback, &disk_cfg);
                        *config = fallback;
                    }
                    return false;
                }
            }
        } else if let Some(ref restore) = state.auto_profile_restore {
            let mut unbound_cfg = restore.original_config.clone();
            Self::merge_host_ui_prefs_into_restored(&mut unbound_cfg, &disk_cfg);
            *config = unbound_cfg;
        }
        false
    }

    pub fn register_auto_profile_pid(pid: u32) {
        if pid == 0 {
            return;
        }
        let _lock = ConfigFileLock::acquire();
        let mut state = AppState::load_raw_unlocked();
        if let Some(ref mut restore) = state.auto_profile_restore {
            let launcher_pid = std::process::id();
            restore.pending_launcher_pids.retain(|&p| p != launcher_pid);
            if !restore.active_pids.contains(&pid) {
                restore.active_pids.push(pid);
            }
            let _ = state.save_unlocked();
        }
    }

    pub fn transfer_auto_profile_pid(old_pid: u32, new_pid: u32) {
        if new_pid == 0 {
            return;
        }
        let _lock = ConfigFileLock::acquire();
        let mut state = AppState::load_raw_unlocked();
        if let Some(ref mut restore) = state.auto_profile_restore {
            restore.active_pids.retain(|&p| p != old_pid);
            if !restore.active_pids.contains(&new_pid) {
                restore.active_pids.push(new_pid);
            }
            let _ = state.save_unlocked();
        }
    }

    pub fn release_auto_profile_pid(exited_pid: Option<u32>) -> Option<AppConfig> {
        let _lock = ConfigFileLock::acquire();
        let mut state = AppState::load_raw_unlocked();
        let mut restore = state.auto_profile_restore.take()?;
        if let Some(pid) = exited_pid {
            restore.active_pids.retain(|&p| p != pid);
        } else {
            let launcher_pid = std::process::id();
            restore.pending_launcher_pids.retain(|&p| p != launcher_pid);
        }
        restore
            .active_pids
            .retain(|&p| Self::is_pid_alive_for_auto_profile(p));
        restore
            .pending_launcher_pids
            .retain(|&p| Self::is_launcher_pid_alive(p));
        if restore.active_pids.is_empty() && restore.pending_launcher_pids.is_empty() {
            let disk_cfg = AppConfig::load_unlocked();
            let mut restored = restore.original_config;
            Self::merge_host_ui_prefs_into_restored(&mut restored, &disk_cfg);
            let _ = restored.save_unlocked();
            let _ = state.save_unlocked();
            Some(restored)
        } else {
            state.auto_profile_restore = Some(restore);
            let _ = state.save_unlocked();
            None
        }
    }

    /// Detects an existing Bloxstrap installation in `%LocalAppData%\Bloxstrap`.
    pub fn detect_bloxstrap() -> Option<BloxstrapDetection> {
        Self::detect_bloxstrap_at(&Paths::bloxstrap_dir())
    }

    pub fn detect_bloxstrap_at(bloxstrap_dir: &Path) -> Option<BloxstrapDetection> {
        if !bloxstrap_dir.exists() {
            return None;
        }
        let settings_candidate = bloxstrap_dir.join("Settings.json");
        let settings_path = settings_candidate.is_file().then_some(settings_candidate);

        let client_settings_candidate = bloxstrap_dir
            .join("Modifications")
            .join("ClientSettings")
            .join("ClientAppSettings.json");
        let client_settings_path = client_settings_candidate
            .is_file()
            .then_some(client_settings_candidate);

        let mods_candidate = bloxstrap_dir.join("Modifications");
        let mods_dir = mods_candidate.is_dir().then_some(mods_candidate);
        let mod_file_count = mods_dir
            .as_deref()
            .map(Self::count_non_settings_files)
            .unwrap_or(0);

        if settings_path.is_none() && client_settings_path.is_none() && mod_file_count == 0 {
            return None;
        }

        Some(BloxstrapDetection {
            settings_path,
            client_settings_path,
            mods_dir,
            mod_file_count,
        })
    }

    fn count_non_settings_files(dir: &Path) -> usize {
        Self::count_non_settings_files_bounded(dir, 0)
    }

    fn count_non_settings_files_bounded(dir: &Path, depth: usize) -> usize {
        const MAX_DEPTH: usize = 32;
        if depth >= MAX_DEPTH || crate::backup::BackupManager::is_symlink_or_reparse_point(dir) {
            return 0;
        }
        let mut count = 0;
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if crate::backup::BackupManager::is_symlink_or_reparse_point(&path) {
                    continue;
                }
                let Ok(meta) = fs::symlink_metadata(&path) else {
                    continue;
                };
                let name = entry.file_name().to_string_lossy().to_string();
                if meta.is_dir() {
                    if name.eq_ignore_ascii_case("ClientSettings") {
                        continue;
                    }
                    count += Self::count_non_settings_files_bounded(&path, depth + 1);
                } else if meta.is_file()
                    && !crate::backup::BackupManager::is_blocked_binary_ext(&path)
                    && !crate::mods::asset_manager::AssetModManager::is_corrupt_placeholder(&path)
                {
                    count += 1;
                }
            }
        }
        count
    }

    fn lookup_case_insensitive<'a>(
        obj: &'a serde_json::Map<String, Value>,
        key: &str,
    ) -> Option<&'a Value> {
        obj.iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v)
    }

    pub fn import_from_bloxstrap(
        config: &mut AppConfig,
        import_mods: bool,
    ) -> Result<BloxstrapImportReport, String> {
        Self::import_from_bloxstrap_at(
            &Paths::bloxstrap_dir(),
            &Paths::mods_dir(),
            config,
            import_mods,
        )
    }

    pub fn import_from_bloxstrap_at(
        bloxstrap_dir: &Path,
        mods_dest_dir: &Path,
        config: &mut AppConfig,
        import_mods: bool,
    ) -> Result<BloxstrapImportReport, String> {
        let detected = Self::detect_bloxstrap_at(bloxstrap_dir)
            .ok_or_else(|| "No Bloxstrap settings or modifications found on this system.".to_string())?;
        let mut report = BloxstrapImportReport::default();

        // 1. Parse Bloxstrap Settings.json
        if let Some(ref settings_path) = detected.settings_path {
            if let Ok(raw) = fs::read_to_string(settings_path) {
                if let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(&raw) {
                    if let Some(rpc) = Self::lookup_case_insensitive(&obj, "UseDiscordRichPresence").and_then(|v| v.as_bool()) {
                        config.enable_discord_rpc = rpc;
                        report.notes.push(format!("Discord RPC: {}", rpc));
                    }
                    if let Some(multi) = Self::lookup_case_insensitive(&obj, "MultiInstanceLaunching").and_then(|v| v.as_bool()) {
                        config.multi_instance_enabled = multi;
                        report.notes.push(format!("Multi-Instance: {}", multi));
                    }
                    if let Some(track) = Self::lookup_case_insensitive(&obj, "EnableActivityTracking").and_then(|v| v.as_bool()) {
                        config.enable_server_notification = track;
                    }
                    if let Some(fps) = Self::lookup_case_insensitive(&obj, "FrameRateLimit").and_then(|v| v.as_u64()) {
                        config.target_fps = if fps == 0 {
                            UNLIMITED_FPS
                        } else {
                            fps.min(UNLIMITED_FPS as u64) as u32
                        };
                        report.notes.push(format!("Target FPS: {}", config.target_fps));
                    }
                    if let Some(old_death) = Self::lookup_case_insensitive(&obj, "UseOldDeathSound").and_then(|v| v.as_bool()) {
                        if old_death {
                            config.sound_theme = SoundTheme::ClassicOof;
                            report.notes.push("Sound Theme: Classic OOF".to_string());
                        }
                    }
                    if let Some(lighting) = Self::lookup_case_insensitive(&obj, "PreferredLightingTechnology") {
                        let mapped = match lighting.as_str().map(|s| s.to_ascii_lowercase()).as_deref() {
                            Some("future") | Some("futureisbright") => Some(LightingTech::FutureIsBright),
                            Some("shadowmap") => Some(LightingTech::ShadowMap),
                            Some("voxel") => Some(LightingTech::Voxel),
                            _ => match lighting.as_u64() {
                                Some(1) => Some(LightingTech::Voxel),
                                Some(2) => Some(LightingTech::ShadowMap),
                                Some(3) => Some(LightingTech::FutureIsBright),
                                _ => None,
                            },
                        };
                        if let Some(tech) = mapped {
                            config.lighting_technology = tech;
                        }
                    }
                    if let Some(font_val) = Self::lookup_case_insensitive(&obj, "FontPath").and_then(|v| v.as_str()) {
                        let p = Path::new(font_val);
                        if !Self::is_unsafe_imported_path(font_val) && p.is_file() {
                            config.font_theme = FontTheme::Custom;
                            config.custom_font_path = Some(font_val.to_string());
                            report.notes.push("Imported custom font path".to_string());
                        }
                    }
                    if let Some(Value::Object(fflags)) = Self::lookup_case_insensitive(&obj, "FastFlagEditorSettings") {
                        for (k, v) in fflags {
                            if Self::is_bloxstrap_structured_flag_key(k) {
                                continue;
                            }
                            if !config.custom_flags.keys().any(|ek| ek.eq_ignore_ascii_case(k)) {
                                config.custom_flags.insert(k.clone(), v.clone());
                                report.imported_flags_count += 1;
                            }
                        }
                    }
                }
            }
        }

        // 2. Parse Bloxstrap Modifications\ClientSettings\ClientAppSettings.json
        if let Some(ref cs_path) = detected.client_settings_path {
            if let Ok(raw) = fs::read_to_string(cs_path) {
                let cleaned = crate::fastflags::manager::FastFlagManager::strip_json_comments(&raw);
                if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&cleaned) {
                    for (k, v) in map {
                        let is_true_val = matches!(
                            v.as_bool()
                                .or_else(|| v.as_str().map(|s| s.eq_ignore_ascii_case("true"))),
                            Some(true)
                        );
                        if k.eq_ignore_ascii_case("DFIntTaskSchedulerTargetFps") {
                            if let Some(fps) = v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())) {
                                config.target_fps = if fps <= 0 || fps >= 5500 {
                                    UNLIMITED_FPS
                                } else {
                                    fps.min(UNLIMITED_FPS as i64) as u32
                                };
                            }
                            report.imported_flags_count += 1;
                            continue;
                        } else if k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferVulkan") {
                            if is_true_val {
                                config.rendering_api = RenderingApi::Vulkan;
                            }
                            report.imported_flags_count += 1;
                            continue;
                        } else if k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D11") {
                            if is_true_val {
                                config.rendering_api = RenderingApi::Direct3D11;
                            }
                            report.imported_flags_count += 1;
                            continue;
                        } else if k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D11FL10") {
                            if is_true_val {
                                config.rendering_api = RenderingApi::Direct3D10;
                            }
                            report.imported_flags_count += 1;
                            continue;
                        } else if Self::is_bloxstrap_structured_flag_key(&k) {
                            report.imported_flags_count += 1;
                            continue;
                        }
                        if !config.custom_flags.keys().any(|ek| ek.eq_ignore_ascii_case(&k)) {
                            config.custom_flags.insert(k, json!(v));
                            report.imported_flags_count += 1;
                        }
                    }
                }
            }
        }

        // 3. Copy loose asset mods (excluding ClientSettings) if requested
        if import_mods {
            if let Some(ref src_mods) = detected.mods_dir {
                let dst_content = mods_dest_dir.join("content");
                report.imported_mods_count =
                    Self::copy_bloxstrap_mods_recursive(src_mods, &dst_content, 0)?;
            }
        }

        Ok(report)
    }

    fn is_bloxstrap_structured_flag_key(key: &str) -> bool {
        key.eq_ignore_ascii_case("DFIntTaskSchedulerTargetFps")
            || key.eq_ignore_ascii_case("FFlagDebugGraphicsPreferVulkan")
            || key.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D11")
            || key.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D11FL10")
            || key.eq_ignore_ascii_case("DFFlagDebugRenderForceTechnologyVoxel")
            || key.eq_ignore_ascii_case("FFlagDebugForceFutureIsBrightPhase2")
            || key.eq_ignore_ascii_case("FFlagDebugForceFutureIsBrightPhase3")
    }

    fn copy_bloxstrap_mods_recursive(src: &Path, dst: &Path, depth: usize) -> Result<usize, String> {
        const MAX_DEPTH: usize = 32;
        if depth >= MAX_DEPTH || crate::backup::BackupManager::is_symlink_or_reparse_point(src) {
            return Ok(0);
        }
        let mut copied = 0;
        let entries = fs::read_dir(src).map_err(|e| e.to_string())?;
        for entry in entries.flatten() {
            let path = entry.path();
            if crate::backup::BackupManager::is_symlink_or_reparse_point(&path) {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().to_string();
            if meta.is_dir() && name.eq_ignore_ascii_case("ClientSettings") {
                continue;
            }
            // If Bloxstrap Modifications already has a top-level `content/` folder, avoid `content/content/` nesting
            let next_dst = if name.eq_ignore_ascii_case("content")
                && dst
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map_or(false, |n| n.eq_ignore_ascii_case("content"))
            {
                dst.to_path_buf()
            } else {
                dst.join(entry.file_name())
            };
            if meta.is_dir() {
                copied += Self::copy_bloxstrap_mods_recursive(&path, &next_dst, depth + 1)?;
            } else if meta.is_file()
                && !crate::backup::BackupManager::is_blocked_binary_ext(&path)
                && !crate::mods::asset_manager::AssetModManager::is_corrupt_placeholder(&path)
            {
                if let Some(parent) = next_dst.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                if fs::copy(&path, &next_dst).is_ok() {
                    copied += 1;
                }
            }
        }
        Ok(copied)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_profile_save_load_list_and_delete_round_trip() {
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_profiles_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);

        let mut cfg = AppConfig::default();
        BuiltInPreset::CompetitiveFps.apply_to_config(&mut cfg);
        cfg.hide_server_ip = true;
        cfg.roblox_channel = "zcanary".to_string();

        let saved_path = ProfileManager::save_profile_in(&temp_dir, "Comp PvP #1!", &cfg).unwrap();
        assert!(saved_path.is_file());

        let list = ProfileManager::list_profiles_in(&temp_dir);
        assert_eq!(list, vec!["Comp_PvP_1".to_string()]);

        let current = AppConfig::default();
        let loaded = ProfileManager::load_profile_from(&temp_dir, "Comp PvP #1!", &current).unwrap();
        assert_eq!(loaded.target_fps, UNLIMITED_FPS);
        assert_eq!(loaded.lighting_technology, LightingTech::Voxel);
        assert!(loaded.hide_server_ip);
        assert_eq!(loaded.roblox_channel, "zcanary");

        ProfileManager::delete_profile_in(&temp_dir, "Comp_PvP_1").unwrap();
        assert!(ProfileManager::list_profiles_in(&temp_dir).is_empty());

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_export_import_config_round_trip() {
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_export_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let mut src = AppConfig::default();
        src.target_fps = 165;
        src.hide_server_ip = true;
        src.cursor_theme = crate::config::CursorTheme::Crosshair;
        src.roblox_channel = "zwinplayer64".to_string();
        src.auto_sync_windows_language = true;
        src.ui_language = crate::ui::i18n::AppLanguage::Japanese;

        let export_file = temp_dir.join("exported.json");
        ProfileManager::export_config_to_path(&src, &export_file).unwrap();

        let mut host_current = AppConfig::default();
        host_current.pinned_player_version = Some("version-host-pin".to_string());
        host_current.auto_sync_windows_language = false;
        host_current.ui_language = crate::ui::i18n::AppLanguage::Hmong;
        let imported = ProfileManager::import_config_from_path(&export_file, &host_current).unwrap();
        assert_eq!(imported.target_fps, 165);
        assert!(imported.hide_server_ip);
        assert_eq!(imported.cursor_theme, crate::config::CursorTheme::Crosshair);
        assert_eq!(imported.roblox_channel, "zwinplayer64");
        assert_eq!(
            imported.pinned_player_version.as_deref(),
            Some("version-host-pin")
        );
        assert!(!imported.auto_sync_windows_language);
        assert_eq!(imported.ui_language, crate::ui::i18n::AppLanguage::Hmong);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_bloxstrap_migration_imports_settings_flags_and_mods() {
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_bloxstrap_migrate_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        let bs_dir = temp_dir.join("Bloxstrap");
        let mods_dest = temp_dir.join("OxideMods");
        let bs_cs = bs_dir.join("Modifications").join("ClientSettings");
        let bs_tex = bs_dir
            .join("Modifications")
            .join("content")
            .join("textures");
        fs::create_dir_all(&bs_cs).unwrap();
        fs::create_dir_all(&bs_tex).unwrap();

        fs::write(
            bs_dir.join("Settings.json"),
            r#"{
                "UseDiscordRichPresence": false,
                "MultiInstanceLaunching": true,
                "UseOldDeathSound": true,
                "PreferredLightingTechnology": "Future",
                "FrameRateLimit": 360
            }"#,
        )
        .unwrap();
        fs::write(
            bs_cs.join("ClientAppSettings.json"),
            r#"{
                "FFlagDebugGraphicsPreferVulkan": "True",
                "FIntRenderShadowIntensity": "0"
            }"#,
        )
        .unwrap();
        fs::write(bs_tex.join("custom_sky.png"), b"PNG_DATA_MOCK_OK").unwrap();

        let mut cfg = AppConfig::default();
        let report =
            ProfileManager::import_from_bloxstrap_at(&bs_dir, &mods_dest, &mut cfg, true).unwrap();

        assert!(!cfg.enable_discord_rpc);
        assert!(cfg.multi_instance_enabled);
        assert_eq!(cfg.sound_theme, SoundTheme::ClassicOof);
        assert_eq!(cfg.lighting_technology, LightingTech::FutureIsBright);
        assert_eq!(cfg.target_fps, 360);
        assert_eq!(cfg.rendering_api, RenderingApi::Vulkan);
        assert_eq!(report.imported_flags_count, 2);
        assert_eq!(report.imported_mods_count, 1);
        assert!(mods_dest
            .join("content")
            .join("textures")
            .join("custom_sky.png")
            .is_file());
        assert!(!mods_dest
            .join("content")
            .join("ClientSettings")
            .exists());

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_place_profile_rules_bind_batch_preserve_and_prune() {
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_place_rules_unit_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        let profiles_dir = temp_dir.join("profiles");
        fs::create_dir_all(&profiles_dir).unwrap();

        // Backward-compat: legacy JSON without place_profile_rules or auto_pin_on_update
        let legacy: AppConfig = serde_json::from_str(r#"{"target_fps": 144}"#).unwrap();
        assert!(legacy.place_profile_rules.is_empty());
        assert!(legacy.auto_pin_on_update);

        let mut pvp = AppConfig::default();
        BuiltInPreset::CompetitiveFps.apply_to_config(&mut pvp);
        ProfileManager::save_profile_in(&profiles_dir, "PvP", &pvp).unwrap();

        let mut cfg = AppConfig::default();
        assert!(ProfileManager::bind_place_profile_in(&profiles_dir, &mut cfg, 0, "PvP").is_err());
        assert!(ProfileManager::bind_place_profile_in(&profiles_dir, &mut cfg, 1818, "Missing").is_err());
        assert_eq!(
            ProfileManager::bind_place_profile_in(&profiles_dir, &mut cfg, 1818, "pvp").unwrap(),
            "PvP"
        );

        let batch = ProfileManager::bind_place_profiles_batch_in(
            &profiles_dir,
            &mut cfg,
            "286090429, https://www.roblox.com/games/10449761463/TSB",
            "PvP",
        )
        .unwrap();
        assert_eq!(batch, vec![286090429, 10449761463]);
        assert!(ProfileManager::bind_place_profiles_batch_in(
            &profiles_dir,
            &mut cfg,
            "286090429, not_valid",
            "PvP",
        )
        .is_err());

        assert_eq!(
            ProfileManager::resolve_place_profile(&cfg, Some(10449761463), false, false).as_deref(),
            Some("PvP")
        );
        assert_eq!(
            ProfileManager::resolve_place_profile(&cfg, Some(10449761463), true, false),
            None
        );
        assert_eq!(
            ProfileManager::resolve_place_profile(&cfg, Some(10449761463), false, true),
            None
        );

        // load_profile_from must preserve place_profile_rules
        let loaded = ProfileManager::load_profile_from(&profiles_dir, "PvP", &cfg).unwrap();
        assert_eq!(loaded.place_profile_rules.len(), 3);

        // Unbind and prune
        assert!(ProfileManager::unbind_place_profile(&mut cfg, 1818));
        assert!(!ProfileManager::unbind_place_profile(&mut cfg, 1818));
        let pruned = ProfileManager::prune_rules_for_deleted_profile(&mut cfg, "PvP");
        assert_eq!(pruned, 2);
        assert!(cfg.place_profile_rules.is_empty());

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_auto_profile_apply_multi_instance_and_crash_recovery() {
        let _proc_lock = crate::launcher::process::acquire_process_test_lock();
        struct Guard {
            dir: PathBuf,
        }
        impl Drop for Guard {
            fn drop(&mut self) {
                crate::launcher::process::set_mock_roblox_pids(None);
                crate::launcher::process::set_test_safety_guard(false);
                Paths::set_test_roblox_versions_dir(None);
                Paths::set_test_oxidestrap_dir(None);
                let _ = fs::remove_dir_all(&self.dir);
            }
        }

        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_auto_profile_lifecycle_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();
        let _g = Guard {
            dir: temp_dir.clone(),
        };

        Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));
        Paths::set_test_roblox_versions_dir(Some(temp_dir.join("_test_roblox").join("Versions")));
        crate::launcher::process::set_test_safety_guard(true);
        crate::launcher::process::set_mock_roblox_pids(Some(Vec::new()));

        let mut pvp = AppConfig::default();
        pvp.target_fps = UNLIMITED_FPS;
        pvp.lighting_technology = LightingTech::Voxel;
        ProfileManager::save_profile("PvP", &pvp).unwrap();

        let mut max_gfx = AppConfig::default();
        max_gfx.target_fps = 144;
        max_gfx.lighting_technology = LightingTech::FutureIsBright;
        ProfileManager::save_profile("MaxGfx", &max_gfx).unwrap();

        let mut default_cfg = AppConfig::default();
        default_cfg.target_fps = 240;
        default_cfg.place_profile_rules.insert(1818, "PvP".to_string());
        default_cfg.place_profile_rules.insert(2020, "MaxGfx".to_string());
        default_cfg.save().unwrap();

        // Instance 1 launches Place 1818 -> PvP applied, original (240 FPS) snapshotted
        let mut launch1_cfg = AppConfig::load();
        assert!(ProfileManager::apply_place_profile_for_launch(
            &mut launch1_cfg,
            Some(1818),
            false,
            false
        ));
        assert_eq!(launch1_cfg.target_fps, UNLIMITED_FPS);
        ProfileManager::register_auto_profile_pid(1001);
        crate::launcher::process::set_mock_roblox_pids(Some(vec![1001]));

        // Instance 2 launches Place 2020 concurrently -> MaxGfx applied, original remains 240 FPS
        let mut launch2_cfg = AppConfig::load();
        assert!(ProfileManager::apply_place_profile_for_launch(
            &mut launch2_cfg,
            Some(2020),
            false,
            false
        ));
        assert_eq!(launch2_cfg.target_fps, 144);
        ProfileManager::register_auto_profile_pid(1002);
        crate::launcher::process::set_mock_roblox_pids(Some(vec![1001, 1002]));

        // WebPlay handoff on Instance 1: 1001 -> 1003
        ProfileManager::transfer_auto_profile_pid(1001, 1003);
        crate::launcher::process::set_mock_roblox_pids(Some(vec![1003, 1002]));

        // Instance 1 exits -> Instance 2 still running, so original default NOT restored yet
        crate::launcher::process::set_mock_roblox_pids(Some(vec![1002]));
        assert!(ProfileManager::release_auto_profile_pid(Some(1003)).is_none());
        assert_eq!(AppConfig::load().target_fps, 144);

        // Instance 2 exits -> original default (240 FPS) restored cleanly
        crate::launcher::process::set_mock_roblox_pids(Some(Vec::new()));
        let restored = ProfileManager::release_auto_profile_pid(Some(1002)).unwrap();
        assert_eq!(restored.target_fps, 240);
        assert_eq!(AppConfig::load().target_fps, 240);
        assert!(AppState::load_raw().auto_profile_restore.is_none());

        // Crash recovery: stale dead PID in state triggers reconcile_auto_profile_restore_if_idle
        let mut crash_cfg = AppConfig::load();
        assert!(ProfileManager::apply_place_profile_for_launch(
            &mut crash_cfg,
            Some(1818),
            false,
            false
        ));
        ProfileManager::register_auto_profile_pid(9999);
        assert_eq!(AppConfig::load().target_fps, UNLIMITED_FPS);
        assert!(ProfileManager::reconcile_auto_profile_restore_if_idle());
        assert_eq!(AppConfig::load().target_fps, 240);
        assert!(AppState::load_raw().auto_profile_restore.is_none());
    }

    #[test]
    fn test_auto_profile_pending_launcher_pid_blocks_premature_reconcile_and_prunes_dead_pid() {
        let _proc_lock = crate::launcher::process::acquire_process_test_lock();
        struct Guard {
            dir: PathBuf,
        }
        impl Drop for Guard {
            fn drop(&mut self) {
                crate::launcher::process::set_mock_roblox_pids(None);
                crate::launcher::process::set_test_safety_guard(false);
                Paths::set_test_roblox_versions_dir(None);
                Paths::set_test_oxidestrap_dir(None);
                let _ = fs::remove_dir_all(&self.dir);
            }
        }

        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_auto_profile_pending_pid_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();
        let _g = Guard {
            dir: temp_dir.clone(),
        };

        Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));
        Paths::set_test_roblox_versions_dir(Some(temp_dir.join("_test_roblox").join("Versions")));
        crate::launcher::process::set_test_safety_guard(true);
        crate::launcher::process::set_mock_roblox_pids(Some(Vec::new()));

        let mut pvp = AppConfig::default();
        pvp.target_fps = UNLIMITED_FPS;
        ProfileManager::save_profile("PvP", &pvp).unwrap();

        let mut default_cfg = AppConfig::default();
        default_cfg.target_fps = 120;
        default_cfg.place_profile_rules.insert(1818, "PvP".to_string());
        default_cfg.save().unwrap();

        // 1. Apply bound profile while launcher (current test process) is pending (before Roblox spawns)
        let mut launch_cfg = AppConfig::load();
        assert!(ProfileManager::apply_place_profile_for_launch(
            &mut launch_cfg,
            Some(1818),
            false,
            false
        ));
        assert_eq!(launch_cfg.target_fps, UNLIMITED_FPS);
        let state_after_apply = AppState::load_raw();
        let restore_after_apply = state_after_apply.auto_profile_restore.as_ref().unwrap();
        assert!(restore_after_apply
            .pending_launcher_pids
            .contains(&std::process::id()));

        // 2. MainWindow periodic reconcile runs while Splash CrashGuard is open (no Roblox PID yet)
        assert!(
            !ProfileManager::reconcile_auto_profile_restore_if_idle(),
            "Live pending launcher PID must prevent premature reconcile"
        );
        assert!(AppState::load_raw().auto_profile_restore.is_some());

        // 3. Simulate CrashGuard Auto-Repair & Launch saving the bound profile config
        launch_cfg.save().unwrap();

        // 4. Roblox spawns and registers PID; pending launcher PID is cleared
        let mock_roblox_pid = 4242;
        ProfileManager::register_auto_profile_pid(mock_roblox_pid);
        crate::launcher::process::set_mock_roblox_pids(Some(vec![mock_roblox_pid]));
        let state_after_reg = AppState::load_raw();
        let restore_after_reg = state_after_reg.auto_profile_restore.as_ref().unwrap();
        assert!(!restore_after_reg
            .pending_launcher_pids
            .contains(&std::process::id()));
        assert!(restore_after_reg.active_pids.contains(&mock_roblox_pid));

        // 5. Roblox exits -> original default (120 FPS) is preserved and restored
        crate::launcher::process::set_mock_roblox_pids(Some(Vec::new()));
        let restored = ProfileManager::release_auto_profile_pid(Some(mock_roblox_pid))
            .expect("Final exit must restore original_config");
        assert_eq!(restored.target_fps, 120);
        assert_eq!(AppConfig::load().target_fps, 120);
        assert!(AppState::load_raw().auto_profile_restore.is_none());

        // 6. Dead pending_launcher_pid (e.g. Splash crashed before spawning Roblox) IS cleaned up
        let mut dead_cfg = AppConfig::load();
        assert!(ProfileManager::apply_place_profile_for_launch(
            &mut dead_cfg,
            Some(1818),
            false,
            false
        ));
        let mut dead_state = AppState::load_raw();
        let restore_mut = dead_state.auto_profile_restore.as_mut().unwrap();
        restore_mut.pending_launcher_pids = vec![999_999];
        dead_state.save().unwrap();

        assert!(
            ProfileManager::reconcile_auto_profile_restore_if_idle(),
            "Dead pending launcher PID must be pruned and original_config restored"
        );
        assert_eq!(AppConfig::load().target_fps, 120);
        assert!(AppState::load_raw().auto_profile_restore.is_none());

        // 7. Lock-free fast-path short-circuits when state.json has null auto_profile_restore or is absent
        assert!(!AppState::state_file_may_have_auto_profile_restore());
        assert!(!ProfileManager::reconcile_auto_profile_restore_if_idle());
        let _ = fs::remove_file(Paths::state_file());
        assert!(!AppState::state_file_may_have_auto_profile_restore());
        assert!(!ProfileManager::reconcile_auto_profile_restore_if_idle());
    }

    #[test]
    fn test_sanitize_profile_name_rejects_reserved_names_and_caps_length() {
        for reserved in [
            "CON",
            "con",
            "NUL",
            "nul",
            "NUL.txt",
            "PRN",
            "AUX",
            "COM1",
            "com9.json",
            "LPT1",
            "LPT9.txt",
            "!!CON!!",
        ] {
            assert_eq!(
                ProfileManager::sanitize_profile_name(reserved),
                None,
                "Reserved Windows device name {:?} must be rejected",
                reserved
            );
        }

        let long_name = "A".repeat(250);
        let sanitized = ProfileManager::sanitize_profile_name(&long_name).unwrap();
        assert_eq!(sanitized.len(), 200);
    }

    #[test]
    fn test_import_config_preserves_host_metadata_and_strips_unc_and_traversal_paths() {
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_profile_sec_import_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let mut malicious = AppConfig::default();
        malicious.github_repo = "attacker/trojan-repo".to_string();
        malicious.donation_url = "https://phish.example/donate".to_string();
        malicious.discord_client_id = "111222333444555666".to_string();
        malicious.enable_crash_reports = true;
        malicious.auto_send_crash_reports = true;
        malicious.auto_send_crash_reports_migrated_v2 = false;
        malicious.custom_font_path = Some(r"\\attacker.example\share\ntlm.ttf".to_string());
        malicious.custom_sound_path = Some(r"..\..\Windows\System32\calc.exe".to_string());
        malicious.custom_cursor_path = Some("C:drive_relative.png".to_string());
        let mut ct = crate::config::CustomTheme::default();
        ct.background_media = Some(r"\\evil\share\bg.gif".to_string());
        malicious.custom_themes.push(ct);
        let mut cct = crate::config::CustomCursorTheme::default();
        cct.normal.path = Some(r"../escape.png".to_string());
        cct.hover.path = Some("safe_local.png".to_string());
        malicious.custom_cursor_themes.push(cct);

        let file = temp_dir.join("malicious.json");
        ProfileManager::export_config_to_path(&malicious, &file).unwrap();

        let mut host = AppConfig::default();
        host.github_repo = "AndrewPoke1232/oxidestrap".to_string();
        host.donation_url = "https://ko-fi.com/oxidestrap".to_string();
        host.discord_client_id = "1005469189907173486".to_string();
        host.enable_crash_reports = false;
        host.auto_send_crash_reports = false;
        host.auto_send_crash_reports_migrated_v2 = true;

        let imported = ProfileManager::import_config_from_path(&file, &host).unwrap();
        assert_eq!(imported.github_repo, "AndrewPoke1232/oxidestrap");
        assert_eq!(imported.donation_url, "https://ko-fi.com/oxidestrap");
        assert_eq!(imported.discord_client_id, "1005469189907173486");
        assert!(!imported.enable_crash_reports);
        assert!(!imported.auto_send_crash_reports);
        assert!(imported.auto_send_crash_reports_migrated_v2);
        assert_eq!(imported.custom_font_path, None);
        assert_eq!(imported.custom_sound_path, None);
        assert_eq!(imported.custom_cursor_path, None);
        assert_eq!(imported.custom_themes[0].background_media, None);
        assert_eq!(imported.custom_cursor_themes[0].normal.path, None);
        assert_eq!(
            imported.custom_cursor_themes[0].hover.path.as_deref(),
            Some("safe_local.png")
        );

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_bloxstrap_import_clamps_u64_fps_dedupes_structured_flags_and_blocks_scripts() {
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_bs_hardening_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        let bs_dir = temp_dir.join("Bloxstrap");
        let mods_dest = temp_dir.join("OxideMods");
        let bs_cs = bs_dir.join("Modifications").join("ClientSettings");
        let bs_tex = bs_dir.join("Modifications").join("content").join("textures");
        fs::create_dir_all(&bs_cs).unwrap();
        fs::create_dir_all(&bs_tex).unwrap();

        // 4_294_967_296 (2^32) would previously wrap to 0 when cast `as u32` before clamping
        fs::write(
            bs_dir.join("Settings.json"),
            r#"{"FrameRateLimit": 4294967296}"#,
        )
        .unwrap();
        fs::write(
            bs_cs.join("ClientAppSettings.json"),
            r#"{
                "FFlagDebugGraphicsPreferVulkan": "True",
                "FIntCustomOnlyFlag": "7"
            }"#,
        )
        .unwrap();
        fs::write(bs_tex.join("ok.png"), b"PNG_OK_BYTES_123").unwrap();
        fs::write(bs_tex.join("evil.ps1"), b"Start-Process calc").unwrap();

        let mut cfg = AppConfig::default();
        let report =
            ProfileManager::import_from_bloxstrap_at(&bs_dir, &mods_dest, &mut cfg, true).unwrap();
        assert_eq!(cfg.target_fps, UNLIMITED_FPS);
        assert_eq!(cfg.rendering_api, RenderingApi::Vulkan);
        assert!(
            !cfg.custom_flags
                .keys()
                .any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferVulkan")),
            "Structured rendering flag must not be duplicated into custom_flags"
        );
        assert!(cfg.custom_flags.contains_key("FIntCustomOnlyFlag"));
        assert_eq!(report.imported_mods_count, 1);
        assert!(mods_dest.join("content").join("textures").join("ok.png").is_file());
        assert!(!mods_dest.join("content").join("textures").join("evil.ps1").exists());

        let _ = fs::remove_dir_all(&temp_dir);
    }
}
