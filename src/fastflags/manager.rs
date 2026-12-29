use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use serde_json::{json, Value};
use crate::config::{
    AppConfig, AppState, LightingTech, MenuStyle, MsaaLevel, NetworkPredictionMode, Paths,
    PhysicsSendRate, RenderingApi, TextureQuality,
};
use crate::fastflags::catalog::{CompactFlagCatalog, FlagScope, OnlineFlagItem};

static INTRA_ROBLOX_XML_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Cross-process RAII lock (`Local\OxideStrap_RobloxXml_Lock`) serializing read-modify-write
/// access to Roblox's `GlobalBasicSettings_13*.xml` across GUI, splash, sync, and watcher processes.
struct RobloxXmlLock {
    _intra_guard: std::sync::MutexGuard<'static, ()>,
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
}

impl RobloxXmlLock {
    fn try_acquire() -> Option<Self> {
        let guard = INTRA_ROBLOX_XML_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::CloseHandle;
            use windows_sys::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
            let name: Vec<u16> = "Local\\OxideStrap_RobloxXml_Lock\0"
                .encode_utf16()
                .collect();
            unsafe {
                let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
                if handle.is_null() {
                    return None;
                }
                let res = WaitForSingleObject(handle, 3000);
                // 0 = WAIT_OBJECT_0, 0x80 = WAIT_ABANDONED
                if res == 0 || res == 0x80 {
                    Some(RobloxXmlLock {
                        _intra_guard: guard,
                        handle,
                    })
                } else {
                    CloseHandle(handle);
                    None
                }
            }
        }
        #[cfg(not(windows))]
        {
            Some(RobloxXmlLock {
                _intra_guard: guard,
            })
        }
    }
}

impl Drop for RobloxXmlLock {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::CloseHandle;
            use windows_sys::Win32::System::Threading::ReleaseMutex;
            unsafe {
                if !self.handle.is_null() {
                    ReleaseMutex(self.handle);
                    CloseHandle(self.handle);
                }
            }
        }
    }
}

/// Presets that can be modified via the UI controls
#[derive(Debug, Clone, PartialEq)]
pub enum PresetUpdate {
    Fps(u32),
    Rendering(RenderingApi),
    Lighting(LightingTech),
    TextureQuality(TextureQuality),
    Msaa(MsaaLevel),
    DisablePostFx(bool),
    DisableGrass(bool),
    MenuStyle(MenuStyle),
    ClassicBubbleChat(bool),
    DisableFaceAnim(bool),
    PhysicsSendRate(PhysicsSendRate),
    NetworkPrediction(NetworkPredictionMode),
    HighThroughputPackets(bool),
}

/// Simple one-click Player-Favored Engine, Replication & Latency Tuning profiles (100% real C++ Roblox Engine tweaks)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkBoostProfile {
    /// Competitive Hit-Reg & Low Latency: 18 verified Roblox Engine render, D3D11 flip, and RakNet socket/packet tweaks
    CompetitiveHitReg,
    /// Max Responsiveness & Zero Delay: 28 verified Roblox Engine FRM, CSG LOD, voxel pause, RakNet 1ms poll & telemetry backoff tweaks
    MaxResponsiveness,
    /// Smooth Anti-Jitter & Frame Pacing: 16 verified Roblox Engine packet-burst buffer, clock-drift lock & stepped LOD anti-stutter tweaks
    SmoothAntiJitter,
    /// Resets all 1-click engine & network booster flags back to vanilla Roblox defaults
    VanillaDefault,
}

impl NetworkBoostProfile {
    pub fn as_config_key(&self) -> Option<&'static str> {
        match self {
            NetworkBoostProfile::CompetitiveHitReg => Some("CompetitiveHitReg"),
            NetworkBoostProfile::MaxResponsiveness => Some("MaxResponsiveness"),
            NetworkBoostProfile::SmoothAntiJitter => Some("SmoothAntiJitter"),
            NetworkBoostProfile::VanillaDefault => None,
        }
    }

    pub fn from_config_key(s: &str) -> Option<Self> {
        match s.trim() {
            "CompetitiveHitReg" => Some(NetworkBoostProfile::CompetitiveHitReg),
            "MaxResponsiveness" => Some(NetworkBoostProfile::MaxResponsiveness),
            "SmoothAntiJitter" => Some(NetworkBoostProfile::SmoothAntiJitter),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FlagSection {
    FpsAndRefresh = 0,
    NetworkAndReplication = 1,
    GraphicsAndRendering = 2,
    LightingAndPostFx = 3,
    InterfaceAndAvatar = 4,
    DebugAndCustom = 5,
}

impl FlagSection {
    pub fn title(&self) -> &'static str {
        match self {
            FlagSection::FpsAndRefresh => "1. FPS & Framerate",
            FlagSection::NetworkAndReplication => "2. Network & Replication",
            FlagSection::GraphicsAndRendering => "3. Graphics & Rendering",
            FlagSection::LightingAndPostFx => "4. Lighting & Post-FX",
            FlagSection::InterfaceAndAvatar => "5. Interface & Avatar",
            FlagSection::DebugAndCustom => "6. Debug & Custom",
        }
    }

    pub fn banner_comment(&self) -> &'static str {
        match self {
            FlagSection::FpsAndRefresh => "// === [1] FPS & FRAMERATE FLAGS ===",
            FlagSection::NetworkAndReplication => "// === [2] NETWORK & REPLICATION FLAGS ===",
            FlagSection::GraphicsAndRendering => "// === [3] GRAPHICS & RENDERING FLAGS ===",
            FlagSection::LightingAndPostFx => "// === [4] LIGHTING & POST-FX FLAGS ===",
            FlagSection::InterfaceAndAvatar => "// === [5] INTERFACE & AVATAR FLAGS ===",
            FlagSection::DebugAndCustom => "// === [6] DEBUG & CUSTOM FLAGS ===",
        }
    }
}

pub struct FastFlagManager;

impl FastFlagManager {
    /// Classifies any FastFlag key into one of the 6 organized sections
    pub fn classify_flag_section(key: &str) -> FlagSection {
        let lower = key.to_ascii_lowercase();
        if lower.contains("fps")
            || lower.contains("refreshrate")
            || lower.contains("taskscheduler")
            || lower.contains("framerate")
        {
            FlagSection::FpsAndRefresh
        } else if lower.contains("network")
            || lower.contains("raknet")
            || lower.contains("packet")
            || lower.contains("physicssend")
            || lower.contains("s2physics")
            || lower.contains("replication")
            || lower.contains("mtusize")
            || lower.contains("recvfrom")
            || lower.contains("updatedelay")
            || lower.contains("telemetrybatch")
        {
            FlagSection::NetworkAndReplication
        } else if lower.contains("graphics")
            || lower.contains("vulkan")
            || lower.contains("d3d")
            || lower.contains("direct3d")
            || lower.contains("opengl")
            || lower.contains("metal")
            || lower.contains("texturequality")
            || lower.contains("antialiasing")
            || lower.contains("msaa")
            || lower.contains("grassdistance")
            || lower.contains("grassmovement")
            || lower.contains("frmquality")
            || lower.contains("csglevelofdetail")
            || lower.contains("dpiscale")
            || lower.contains("altenter")
            || lower.contains("wireframe")
            || lower.contains("meshlod")
        {
            FlagSection::GraphicsAndRendering
        } else if lower.contains("futureisbright")
            || lower.contains("technologyvoxel")
            || lower.contains("voxelizer")
            || lower.contains("postfx")
            || lower.contains("bloom")
            || lower.contains("lightbaking")
            || lower.contains("shadow")
            || lower.contains("skygray")
            || lower.contains("lighting")
        {
            FlagSection::LightingAndPostFx
        } else if lower.contains("ingamemenu")
            || lower.contains("newigmindua")
            || lower.contains("bubblechat")
            || lower.contains("faceanim")
            || lower.contains("dynamichead")
            || lower.contains("animationlodfacs")
            || lower.contains("topbar")
        {
            FlagSection::InterfaceAndAvatar
        } else {
            FlagSection::DebugAndCustom
        }
    }

    /// Strips leading UTF-8 BOM (`\u{FEFF}`) and any `//` comment lines from raw editor text
    /// so valid JSON can be parsed even if the file has a BOM or commented lines.
    pub fn strip_json_comments(raw_json: &str) -> String {
        let stripped = raw_json.strip_prefix('\u{FEFF}').unwrap_or(raw_json);
        let mut out = String::with_capacity(stripped.len());
        for (i, line) in stripped.lines().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            if line.trim_start().starts_with("//") {
                // Keep empty line to preserve approximate line numbers without breaking JSON syntax
            } else {
                out.push_str(line);
            }
        }
        out
    }

    fn parse_existing_flags_json(raw: &str) -> Option<serde_json::Map<String, Value>> {
        let cleaned = Self::strip_json_comments(raw);
        if cleaned.trim().is_empty() {
            return Some(serde_json::Map::new());
        }
        serde_json::from_str(&cleaned).ok().or_else(|| {
            let no_trailing = crate::launcher::crash_doctor::CrashDoctor::sanitize_json_commas(&cleaned);
            serde_json::from_str(&no_trailing).ok()
        })
    }

    /// Formats a FastFlags map into a clean, section-organized RFC 8259 JSON string.
    /// Flags are grouped in section order (FPS -> Network -> Graphics -> Lighting -> Interface -> Debug/Custom)
    /// with a blank separator line between each non-empty section so it is both easy to read and 100% valid JSON when loaded by Roblox.
    pub fn format_flags_map_categorized(map: &serde_json::Map<String, Value>) -> String {
        if map.is_empty() {
            return "{}".to_string();
        }

        let sections = [
            FlagSection::FpsAndRefresh,
            FlagSection::NetworkAndReplication,
            FlagSection::GraphicsAndRendering,
            FlagSection::LightingAndPostFx,
            FlagSection::InterfaceAndAvatar,
            FlagSection::DebugAndCustom,
        ];

        let mut grouped: Vec<(FlagSection, Vec<(&String, &Value)>)> = Vec::new();
        for &sec in &sections {
            let mut items: Vec<(&String, &Value)> = map
                .iter()
                .filter(|(k, _)| Self::classify_flag_section(k) == sec)
                .collect();
            if !items.is_empty() {
                items.sort_by(|(a, _), (b, _)| {
                    if *a == "DFIntTaskSchedulerTargetFps" {
                        std::cmp::Ordering::Less
                    } else if *b == "DFIntTaskSchedulerTargetFps" {
                        std::cmp::Ordering::Greater
                    } else {
                        a.cmp(b)
                    }
                });
                grouped.push((sec, items));
            }
        }

        let total_keys = map.len();
        let mut emitted_keys = 0usize;
        let mut out = String::from("{\n");

        for (group_idx, (_sec, items)) in grouped.iter().enumerate() {
            if group_idx > 0 {
                out.push('\n');
            }
            for (k, v) in items {
                emitted_keys += 1;
                let key_json = serde_json::to_string(k).unwrap_or_else(|_| format!("\"{}\"", k));
                let val_json = serde_json::to_string_pretty(v).unwrap_or_else(|_| "null".to_string());
                let val_indented = if val_json.contains('\n') {
                    val_json.replace('\n', "\n  ")
                } else {
                    val_json
                };
                if emitted_keys < total_keys {
                    out.push_str(&format!("  {}: {},\n", key_json, val_indented));
                } else {
                    out.push_str(&format!("  {}: {}\n", key_json, val_indented));
                }
            }
        }

        out.push('}');
        out
    }

    /// Counts how many active flags exist in each section and returns `(section, count, first_key)`
    pub fn count_flags_by_section(raw_json: &str) -> Vec<(FlagSection, usize, String)> {
        let cleaned = Self::strip_json_comments(raw_json);
        let map: serde_json::Map<String, Value> = match serde_json::from_str(&cleaned) {
            Ok(m) => m,
            Err(_) => return Vec::new(),
        };

        let sections = [
            FlagSection::FpsAndRefresh,
            FlagSection::NetworkAndReplication,
            FlagSection::GraphicsAndRendering,
            FlagSection::LightingAndPostFx,
            FlagSection::InterfaceAndAvatar,
            FlagSection::DebugAndCustom,
        ];

        let mut summary = Vec::new();
        for &sec in &sections {
            let mut keys: Vec<&String> = map
                .keys()
                .filter(|k| Self::classify_flag_section(k) == sec)
                .collect();
            if !keys.is_empty() {
                keys.sort_by(|a, b| {
                    if *a == "DFIntTaskSchedulerTargetFps" {
                        std::cmp::Ordering::Less
                    } else if *b == "DFIntTaskSchedulerTargetFps" {
                        std::cmp::Ordering::Greater
                    } else {
                        a.cmp(b)
                    }
                });
                summary.push((sec, keys.len(), keys[0].clone()));
            }
        }
        summary
    }
    pub fn generate_flags(config: &AppConfig) -> HashMap<String, Value> {
        let mut flags = HashMap::new();

        // 1. Framerate / FPS Limiter
        let fps = if config.target_fps >= 2147483647 {
            crate::config::UNLIMITED_FPS
        } else if config.target_fps >= crate::config::UNLIMITED_FPS {
            config.target_fps
        } else {
            config.target_fps
        };
        flags.insert(
            "DFIntTaskSchedulerTargetFps".to_string(),
            json!(fps),
        );

        // Disable internal engine 240 cap clamp & refresh-rate ceiling guard
        flags.insert(
            "FFlagTaskSchedulerLimitTargetFpsTo240".to_string(),
            json!("False"),
        );
        flags.insert(
            "FFlagTaskSchedulerLimitTargetFpsTo2402".to_string(),
            json!("False"),
        );
        flags.insert(
            "FFlagEnableRefreshRateGuard".to_string(),
            json!("False"),
        );

        // 1b. Apply active 1-Click Player-Favored Engine Boost profile FIRST (pure non-visual C++ engine tweaks)
        // so explicit user presets below (such as RenderingApi::Vulkan, TextureQuality, Grass, MSAA, or manual overrides)
        // ALWAYS take precedence and are never clobbered on game launch (`apply_to_version`).
        let has_active_boost = if let Some(profile) = config
            .active_network_boost
            .as_deref()
            .and_then(NetworkBoostProfile::from_config_key)
        {
            let mut boost_map = serde_json::Map::new();
            let _ = Self::insert_profile_engine_flags(profile, &mut boost_map);
            for (k, v) in boost_map {
                flags.insert(k, v);
            }
            true
        } else {
            false
        };

        // 2. Rendering Backend (Vulkan / Direct3D 11 / Direct3D 10 / Automatic - strictly preserved!)
        match config.rendering_api {
            RenderingApi::Automatic => {}
            RenderingApi::Direct3D11 => {
                flags.insert("FFlagDebugGraphicsDisableVulkan".to_string(), json!("True"));
                flags.insert("FFlagDebugGraphicsPreferD3D11".to_string(), json!("True"));
                flags.insert("FFlagDebugGraphicsPreferVulkan".to_string(), json!("False"));
            }
            RenderingApi::Direct3D10 => {
                flags.insert("FFlagDebugGraphicsDisableVulkan".to_string(), json!("True"));
                flags.insert("FFlagDebugGraphicsPreferD3D11FL10".to_string(), json!("True"));
            }
            RenderingApi::Vulkan => {
                flags.insert("FFlagDebugGraphicsPreferVulkan".to_string(), json!("True"));
                flags.insert("FFlagDebugGraphicsDisableVulkan".to_string(), json!("False"));
            }
        }

        // 3. Lighting Technology
        match config.lighting_technology {
            LightingTech::Default => {}
            LightingTech::FutureIsBright => {
                flags.insert("FFlagDebugForceFutureIsBrightPhase3".to_string(), json!("True"));
                flags.insert("DFFlagDebugRenderForceTechnologyVoxel".to_string(), json!("False"));
            }
            LightingTech::ShadowMap => {
                flags.insert("FFlagDebugForceFutureIsBrightPhase3".to_string(), json!("False"));
                flags.insert("DFFlagDebugRenderForceTechnologyVoxel".to_string(), json!("False"));
            }
            LightingTech::Voxel => {
                flags.insert("DFFlagDebugRenderForceTechnologyVoxel".to_string(), json!("True"));
                flags.insert("FFlagDebugForceFutureIsBrightPhase3".to_string(), json!("False"));
            }
        }

        // 4. Performance & Graphics Optimizations
        match config.texture_quality {
            TextureQuality::Default => {}
            TextureQuality::Low => {
                flags.insert("DFFlagTextureQualityOverrideEnabled".to_string(), json!("True"));
                flags.insert("DFIntTextureQualityOverride".to_string(), json!(1));
            }
            TextureQuality::Medium => {
                flags.insert("DFFlagTextureQualityOverrideEnabled".to_string(), json!("True"));
                flags.insert("DFIntTextureQualityOverride".to_string(), json!(2));
            }
            TextureQuality::High => {
                flags.insert("DFFlagTextureQualityOverrideEnabled".to_string(), json!("True"));
                flags.insert("DFIntTextureQualityOverride".to_string(), json!(3));
            }
        }

        match config.msaa_antialiasing {
            MsaaLevel::Default => {}
            MsaaLevel::Off => {
                flags.insert("FIntAntialiasingQuality".to_string(), json!(0));
            }
            MsaaLevel::X2 => {
                flags.insert("FIntAntialiasingQuality".to_string(), json!(2));
            }
            MsaaLevel::X4 => {
                flags.insert("FIntAntialiasingQuality".to_string(), json!(4));
            }
        }

        if config.disable_post_fx {
            flags.insert("FFlagDisablePostFx".to_string(), json!("True"));
        }

        if config.disable_terrain_grass {
            flags.insert("FIntFRMMaxGrassDistance".to_string(), json!(0));
            flags.insert("FIntFRMMinGrassDistance".to_string(), json!(0));
        }

        // 5. Interface Nostalgia & Classic Experience
        match config.menu_style {
            MenuStyle::Default => {}
            MenuStyle::Classic2020 => {
                flags.insert("FFlagEnableInGameMenuChrome".to_string(), json!("False"));
                flags.insert("FFlagDisableNewIGMinDUA".to_string(), json!("True"));
            }
        }

        if config.classic_bubble_chat {
            flags.insert("FFlagEnableBubbleChatFromChatService".to_string(), json!("False"));
        }

        if config.disable_facial_animation {
            flags.insert("FFlagDisableFaceAnim".to_string(), json!("True"));
            flags.insert("DFFlagEnableDynamicHeadByDefault".to_string(), json!("False"));
            flags.insert("DFIntAnimationLodFacsDistanceMin".to_string(), json!(0));
            flags.insert("DFIntAnimationLodFacsDistanceMax".to_string(), json!(0));
            flags.insert("DFIntAnimationLodFacsVisibilityDenominator".to_string(), json!(0));
        }

        // 6. Replication & Network Tuning (100% real Roblox C++ engine flags)
        match config.physics_send_rate {
            PhysicsSendRate::Default => {}
            PhysicsSendRate::Hz30 => {
                flags.insert("DFIntS2PhysicsSenderRate".to_string(), json!(30));
            }
            PhysicsSendRate::Hz60 => {
                flags.insert("DFIntS2PhysicsSenderRate".to_string(), json!(60));
            }
        }

        match config.network_prediction_mode {
            NetworkPredictionMode::Default => {}
            NetworkPredictionMode::LowLatency => {
                flags.insert("DFIntMaxAcceptableUpdateDelay".to_string(), json!(1));
                flags.insert("DFIntClientPacketMaxDelayMs".to_string(), json!(1));
            }
            NetworkPredictionMode::HighSmoothing => {
                flags.insert("DFIntMaxAcceptableUpdateDelay".to_string(), json!(8));
                flags.insert("DFIntClientPacketMaxDelayMs".to_string(), json!(4));
            }
        }

        if config.high_throughput_packets {
            flags.insert("DFIntLargePacketQueueSizeCutoffMB".to_string(), json!(1000));
        }

        // 7. Input & Fullscreen Optimizations
        flags.insert(
            "FFlagHandleAltEnterFullscreenManually".to_string(),
            json!("False"),
        );

        // 8. Merge custom user flags (scrubbing fake community flags and obsolete graphics-locking booster remnants)
        for (key, val) in &config.custom_flags {
            if Self::is_fake_community_flag(key) {
                continue;
            }
            if has_active_boost && Self::is_booster_managed_flag(key) {
                continue;
            }
            // Never allow DisableDirect3D11 (any case) to break Direct3D 11 / Direct3D 10 selection,
            // while preserving it under Vulkan / Automatic.
            if matches!(
                config.rendering_api,
                RenderingApi::Direct3D11 | RenderingApi::Direct3D10
            ) && key.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")
            {
                continue;
            }
            // Skip mixed-case shadow duplicates of canonical FPS / renderer keys
            // (preserving canonical-case user entries so CrashDoctor can diagnose explicit conflicts,
            // while full `sanitize_flags_map` cleans up before Roblox launch).
            const CANONICAL_DEDUP_KEYS: &[&str] = &[
                "DFIntTaskSchedulerTargetFps",
                "FFlagTaskSchedulerLimitTargetFpsTo240",
                "FFlagTaskSchedulerLimitTargetFpsTo2402",
                "FFlagEnableRefreshRateGuard",
                "FFlagDebugGraphicsPreferVulkan",
                "FFlagDebugGraphicsPreferD3D11",
                "FFlagDebugGraphicsPreferD3D11FL10",
                "FFlagDebugGraphicsPreferD3D12",
                "FFlagDebugGraphicsDisableVulkan",
            ];
            if CANONICAL_DEDUP_KEYS
                .iter()
                .any(|&canon| key != canon && key.eq_ignore_ascii_case(canon))
            {
                continue;
            }
            let target_key = if key.eq_ignore_ascii_case("FFlagHandleAltEnterFullscreenManually") {
                "FFlagHandleAltEnterFullscreenManually".to_string()
            } else {
                key.clone()
            };
            flags.insert(target_key, val.clone());
        }

        flags
    }

    fn remove_keys_ci(map: &mut serde_json::Map<String, Value>, keys: &[&str]) {
        map.retain(|k, _| !keys.iter().any(|target| k.eq_ignore_ascii_case(target)));
    }

    fn get_flag_ci<'a>(map: &'a serde_json::Map<String, Value>, key: &str) -> Option<&'a Value> {
        map.get(key).or_else(|| {
            map.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v)
        })
    }

    /// Returns `true` only when `config`'s structured preset fields faithfully reproduce `(key, val)`.
    /// Custom numeric/boolean values that do not map to an active preset variant (such as
    /// `FIntFRMMaxGrassDistance = 500`, `DFIntS2PhysicsSenderRate = 120`, `FIntAntialiasingQuality = 8`,
    /// or `DFIntLargePacketQueueSizeCutoffMB = 50`) return `false` so they stay in `config.custom_flags`.
    fn is_preset_value_represented_by_config(key: &str, val: &Value, config: &AppConfig) -> bool {
        let is_true_val = |v: &Value| -> bool {
            v.as_bool() == Some(true)
                || v == &json!(1)
                || v.as_str().map_or(false, |s| s.eq_ignore_ascii_case("true"))
        };
        let is_false_val = |v: &Value| -> bool {
            v.as_bool() == Some(false)
                || v.as_str().map_or(false, |s| s.eq_ignore_ascii_case("false"))
        };
        let as_int = |v: &Value| -> Option<i64> {
            v.as_i64()
                .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
        };

        if key.eq_ignore_ascii_case("DFIntTaskSchedulerTargetFps") {
            return as_int(val).map_or(false, |n| n >= 0);
        }
        if key.eq_ignore_ascii_case("FFlagTaskSchedulerLimitTargetFpsTo240")
            || key.eq_ignore_ascii_case("FFlagTaskSchedulerLimitTargetFpsTo2402")
            || key.eq_ignore_ascii_case("FFlagEnableRefreshRateGuard")
        {
            return is_false_val(val);
        }
        if key.eq_ignore_ascii_case("FFlagDebugGraphicsPreferVulkan")
            || key.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D11")
            || key.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D11FL10")
            || key.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D12")
            || key.eq_ignore_ascii_case("FFlagDebugGraphicsDisableVulkan")
        {
            return config.rendering_api != RenderingApi::Automatic;
        }
        if key.eq_ignore_ascii_case("FFlagDebugForceFutureIsBrightPhase3")
            || key.eq_ignore_ascii_case("DFFlagDebugRenderForceTechnologyVoxel")
        {
            return config.lighting_technology != LightingTech::Default;
        }
        if key.eq_ignore_ascii_case("DFFlagTextureQualityOverrideEnabled") {
            return config.texture_quality != TextureQuality::Default && is_true_val(val);
        }
        if key.eq_ignore_ascii_case("DFIntTextureQualityOverride") {
            return matches!(
                (&config.texture_quality, as_int(val)),
                (TextureQuality::Low, Some(1))
                    | (TextureQuality::Medium, Some(2))
                    | (TextureQuality::High, Some(3))
            );
        }
        if key.eq_ignore_ascii_case("FIntAntialiasingQuality") {
            return matches!(
                (&config.msaa_antialiasing, as_int(val)),
                (MsaaLevel::Off, Some(0))
                    | (MsaaLevel::X2, Some(2))
                    | (MsaaLevel::X4, Some(4))
            );
        }
        if key.eq_ignore_ascii_case("FFlagDisablePostFx") {
            return config.disable_post_fx && is_true_val(val);
        }
        if key.eq_ignore_ascii_case("FIntFRMMaxGrassDistance")
            || key.eq_ignore_ascii_case("FIntFRMMinGrassDistance")
        {
            return config.disable_terrain_grass && as_int(val) == Some(0);
        }
        if key.eq_ignore_ascii_case("FFlagEnableInGameMenuChrome") {
            return config.menu_style == MenuStyle::Classic2020 && is_false_val(val);
        }
        if key.eq_ignore_ascii_case("FFlagDisableNewIGMinDUA") {
            return config.menu_style == MenuStyle::Classic2020 && is_true_val(val);
        }
        if key.eq_ignore_ascii_case("FFlagEnableBubbleChatFromChatService") {
            return config.classic_bubble_chat && is_false_val(val);
        }
        if key.eq_ignore_ascii_case("FFlagDisableFaceAnim") {
            return config.disable_facial_animation && is_true_val(val);
        }
        if key.eq_ignore_ascii_case("DFFlagEnableDynamicHeadByDefault") {
            return config.disable_facial_animation && is_false_val(val);
        }
        if key.eq_ignore_ascii_case("DFIntAnimationLodFacsDistanceMin")
            || key.eq_ignore_ascii_case("DFIntAnimationLodFacsDistanceMax")
            || key.eq_ignore_ascii_case("DFIntAnimationLodFacsVisibilityDenominator")
        {
            return config.disable_facial_animation && as_int(val) == Some(0);
        }
        if key.eq_ignore_ascii_case("DFIntS2PhysicsSenderRate") {
            return matches!(
                (&config.physics_send_rate, as_int(val)),
                (PhysicsSendRate::Hz30, Some(30)) | (PhysicsSendRate::Hz60, Some(60))
            );
        }
        if key.eq_ignore_ascii_case("DFIntMaxAcceptableUpdateDelay") {
            return matches!(
                (&config.network_prediction_mode, as_int(val)),
                (NetworkPredictionMode::LowLatency, Some(1))
                    | (NetworkPredictionMode::HighSmoothing, Some(8))
            );
        }
        if key.eq_ignore_ascii_case("DFIntClientPacketMaxDelayMs") {
            return matches!(
                (&config.network_prediction_mode, as_int(val)),
                (NetworkPredictionMode::LowLatency, Some(1))
                    | (NetworkPredictionMode::HighSmoothing, Some(4))
            );
        }
        if key.eq_ignore_ascii_case("DFIntLargePacketQueueSizeCutoffMB") {
            return config.high_throughput_packets && as_int(val) == Some(1000);
        }
        false
    }

    /// Updates specific preset keys within an existing JSON text while preserving all custom flags and formatting
    pub fn update_preset_in_json(raw_json: &str, update: &PresetUpdate) -> Result<String, String> {
        let cleaned = Self::strip_json_comments(raw_json);
        let mut map: serde_json::Map<String, Value> = serde_json::from_str(&cleaned)
            .map_err(|e| format!("Invalid JSON: {}", e))?;

        match update {
            PresetUpdate::Fps(fps) => {
                let target = if *fps >= 2147483647 {
                    json!(crate::config::UNLIMITED_FPS)
                } else {
                    json!(fps)
                };
                Self::remove_keys_ci(
                    &mut map,
                    &[
                        "DFIntTaskSchedulerTargetFps",
                        "FFlagTaskSchedulerLimitTargetFpsTo240",
                        "FFlagTaskSchedulerLimitTargetFpsTo2402",
                        "FFlagEnableRefreshRateGuard",
                    ],
                );
                map.insert("DFIntTaskSchedulerTargetFps".to_string(), target);
                map.insert("FFlagTaskSchedulerLimitTargetFpsTo240".to_string(), json!("False"));
                map.insert("FFlagTaskSchedulerLimitTargetFpsTo2402".to_string(), json!("False"));
                map.insert("FFlagEnableRefreshRateGuard".to_string(), json!("False"));
            }
            PresetUpdate::Rendering(api) => {
                Self::remove_keys_ci(
                    &mut map,
                    &[
                        "FFlagDebugGraphicsPreferVulkan",
                        "FFlagDebugGraphicsPreferD3D11",
                        "FFlagDebugGraphicsPreferD3D11FL10",
                        "FFlagDebugGraphicsPreferD3D12",
                        "FFlagDebugGraphicsDisableVulkan",
                        "FFlagDebugGraphicsDisableDirect3D11",
                    ],
                );

                match api {
                    RenderingApi::Direct3D11 => {
                        map.insert("FFlagDebugGraphicsDisableVulkan".into(), json!("True"));
                        map.insert("FFlagDebugGraphicsPreferD3D11".into(), json!("True"));
                        map.insert("FFlagDebugGraphicsPreferVulkan".into(), json!("False"));
                    }
                    RenderingApi::Direct3D10 => {
                        map.insert("FFlagDebugGraphicsDisableVulkan".into(), json!("True"));
                        map.insert("FFlagDebugGraphicsPreferD3D11FL10".into(), json!("True"));
                    }
                    RenderingApi::Vulkan => {
                        map.insert("FFlagDebugGraphicsPreferVulkan".into(), json!("True"));
                        map.insert("FFlagDebugGraphicsDisableVulkan".into(), json!("False"));
                    }
                    RenderingApi::Automatic => {}
                }
            }
            PresetUpdate::Lighting(tech) => {
                Self::remove_keys_ci(
                    &mut map,
                    &[
                        "FFlagDebugForceFutureIsBrightPhase3",
                        "DFFlagDebugRenderForceTechnologyVoxel",
                    ],
                );

                match tech {
                    LightingTech::FutureIsBright => {
                        map.insert("FFlagDebugForceFutureIsBrightPhase3".into(), json!("True"));
                        map.insert("DFFlagDebugRenderForceTechnologyVoxel".into(), json!("False"));
                    }
                    LightingTech::ShadowMap => {
                        map.insert("FFlagDebugForceFutureIsBrightPhase3".into(), json!("False"));
                        map.insert("DFFlagDebugRenderForceTechnologyVoxel".into(), json!("False"));
                    }
                    LightingTech::Voxel => {
                        map.insert("DFFlagDebugRenderForceTechnologyVoxel".into(), json!("True"));
                        map.insert("FFlagDebugForceFutureIsBrightPhase3".into(), json!("False"));
                    }
                    LightingTech::Default => {}
                }
            }
            PresetUpdate::TextureQuality(tq) => {
                Self::remove_keys_ci(
                    &mut map,
                    &[
                        "DFFlagTextureQualityOverrideEnabled",
                        "DFIntTextureQualityOverride",
                    ],
                );
                match tq {
                    TextureQuality::Default => {}
                    TextureQuality::Low => {
                        map.insert("DFFlagTextureQualityOverrideEnabled".into(), json!("True"));
                        map.insert("DFIntTextureQualityOverride".into(), json!(1));
                    }
                    TextureQuality::Medium => {
                        map.insert("DFFlagTextureQualityOverrideEnabled".into(), json!("True"));
                        map.insert("DFIntTextureQualityOverride".into(), json!(2));
                    }
                    TextureQuality::High => {
                        map.insert("DFFlagTextureQualityOverrideEnabled".into(), json!("True"));
                        map.insert("DFIntTextureQualityOverride".into(), json!(3));
                    }
                }
            }
            PresetUpdate::Msaa(msaa) => {
                Self::remove_keys_ci(&mut map, &["FIntAntialiasingQuality"]);
                match msaa {
                    MsaaLevel::Default => {}
                    MsaaLevel::Off => {
                        map.insert("FIntAntialiasingQuality".into(), json!(0));
                    }
                    MsaaLevel::X2 => {
                        map.insert("FIntAntialiasingQuality".into(), json!(2));
                    }
                    MsaaLevel::X4 => {
                        map.insert("FIntAntialiasingQuality".into(), json!(4));
                    }
                }
            }
            PresetUpdate::DisablePostFx(val) => {
                Self::remove_keys_ci(&mut map, &["FFlagDisablePostFx"]);
                if *val {
                    map.insert("FFlagDisablePostFx".into(), json!("True"));
                }
            }
            PresetUpdate::DisableGrass(val) => {
                Self::remove_keys_ci(
                    &mut map,
                    &["FIntFRMMaxGrassDistance", "FIntFRMMinGrassDistance"],
                );
                if *val {
                    map.insert("FIntFRMMaxGrassDistance".into(), json!(0));
                    map.insert("FIntFRMMinGrassDistance".into(), json!(0));
                }
            }
            PresetUpdate::MenuStyle(style) => {
                Self::remove_keys_ci(
                    &mut map,
                    &["FFlagEnableInGameMenuChrome", "FFlagDisableNewIGMinDUA"],
                );
                match style {
                    MenuStyle::Default => {}
                    MenuStyle::Classic2020 => {
                        map.insert("FFlagEnableInGameMenuChrome".into(), json!("False"));
                        map.insert("FFlagDisableNewIGMinDUA".into(), json!("True"));
                    }
                }
            }
            PresetUpdate::ClassicBubbleChat(val) => {
                Self::remove_keys_ci(&mut map, &["FFlagEnableBubbleChatFromChatService"]);
                if *val {
                    map.insert("FFlagEnableBubbleChatFromChatService".into(), json!("False"));
                }
            }
            PresetUpdate::DisableFaceAnim(val) => {
                Self::remove_keys_ci(
                    &mut map,
                    &[
                        "FFlagDisableFaceAnim",
                        "DFFlagEnableDynamicHeadByDefault",
                        "DFIntAnimationLodFacsDistanceMin",
                        "DFIntAnimationLodFacsDistanceMax",
                        "DFIntAnimationLodFacsVisibilityDenominator",
                    ],
                );
                if *val {
                    map.insert("FFlagDisableFaceAnim".into(), json!("True"));
                    map.insert("DFFlagEnableDynamicHeadByDefault".into(), json!("False"));
                    map.insert("DFIntAnimationLodFacsDistanceMin".into(), json!(0));
                    map.insert("DFIntAnimationLodFacsDistanceMax".into(), json!(0));
                    map.insert("DFIntAnimationLodFacsVisibilityDenominator".into(), json!(0));
                }
            }
            PresetUpdate::PhysicsSendRate(rate) => {
                Self::remove_keys_ci(&mut map, &["DFIntS2PhysicsSenderRate"]);
                match rate {
                    PhysicsSendRate::Default => {}
                    PhysicsSendRate::Hz30 => {
                        map.insert("DFIntS2PhysicsSenderRate".into(), json!(30));
                    }
                    PhysicsSendRate::Hz60 => {
                        map.insert("DFIntS2PhysicsSenderRate".into(), json!(60));
                    }
                }
            }
            PresetUpdate::NetworkPrediction(mode) => {
                Self::remove_keys_ci(
                    &mut map,
                    &[
                        "DFIntNetworkPredictPhysFactor",
                        "DFIntMaxAcceptableUpdateDelay",
                        "DFIntClientPacketMaxDelayMs",
                    ],
                );
                match mode {
                    NetworkPredictionMode::Default => {}
                    NetworkPredictionMode::LowLatency => {
                        map.insert("DFIntMaxAcceptableUpdateDelay".into(), json!(1));
                        map.insert("DFIntClientPacketMaxDelayMs".into(), json!(1));
                    }
                    NetworkPredictionMode::HighSmoothing => {
                        map.insert("DFIntMaxAcceptableUpdateDelay".into(), json!(8));
                        map.insert("DFIntClientPacketMaxDelayMs".into(), json!(4));
                    }
                }
            }
            PresetUpdate::HighThroughputPackets(val) => {
                Self::remove_keys_ci(
                    &mut map,
                    &[
                        "DFIntRakNetMaxSplitPackets",
                        "DFIntLargePacketQueueSizeCutoffMB",
                    ],
                );
                if *val {
                    map.insert("DFIntLargePacketQueueSizeCutoffMB".into(), json!(1000));
                }
            }
        }

        Ok(Self::format_flags_map_categorized(&map))
    }

    /// Synchronizes AppConfig fields from a parsed FastFlags map
    pub fn sync_config_from_flags_map(parsed: &serde_json::Map<String, Value>, config: &mut AppConfig) {
        let is_true_val = |v: &Value| -> bool {
            v.as_bool() == Some(true)
                || v == &json!(1)
                || v.as_str().map_or(false, |s| s.eq_ignore_ascii_case("true"))
        };
        let is_false_val = |v: &Value| -> bool {
            v.as_bool() == Some(false)
                || v.as_str().map_or(false, |s| s.eq_ignore_ascii_case("false"))
        };
        let has_true_ci = |target: &str| -> bool {
            parsed
                .iter()
                .any(|(k, v)| k.eq_ignore_ascii_case(target) && is_true_val(v))
        };

        // 1. FPS Limiter
        if let Some(val) = Self::get_flag_ci(parsed, "DFIntTaskSchedulerTargetFps") {
            let fps_num_opt = if let Some(n) = val.as_i64() {
                Some(n)
            } else if let Some(s) = val.as_str() {
                s.trim().parse::<i64>().ok()
            } else {
                None
            };
            if let Some(fps_num) = fps_num_opt {
                if fps_num >= 2147483647 {
                    config.target_fps = crate::config::UNLIMITED_FPS;
                } else if fps_num >= 0 {
                    config.target_fps = fps_num as u32;
                }
                // Negative or unparseable values preserve the existing/default valid target_fps
                // instead of coercing to 0 FPS (which freezes client startup).
            }
        }

        // 2. Rendering API
        let is_vulkan = has_true_ci("FFlagDebugGraphicsPreferVulkan");
        let is_d3d11 = has_true_ci("FFlagDebugGraphicsPreferD3D11");
        let is_d3d10 = has_true_ci("FFlagDebugGraphicsPreferD3D11FL10");

        if is_vulkan {
            config.rendering_api = RenderingApi::Vulkan;
        } else if is_d3d11 {
            config.rendering_api = RenderingApi::Direct3D11;
        } else if is_d3d10 {
            config.rendering_api = RenderingApi::Direct3D10;
        } else {
            config.rendering_api = RenderingApi::Automatic;
        }

        // 3. Lighting Tech
        let fib = Self::get_flag_ci(parsed, "FFlagDebugForceFutureIsBrightPhase3")
            .map(is_true_val)
            .unwrap_or(false);
        let voxel = Self::get_flag_ci(parsed, "DFFlagDebugRenderForceTechnologyVoxel")
            .map(is_true_val)
            .unwrap_or(false);
        let fib_false = Self::get_flag_ci(parsed, "FFlagDebugForceFutureIsBrightPhase3")
            .map(is_false_val)
            .unwrap_or(false);
        let voxel_false = Self::get_flag_ci(parsed, "DFFlagDebugRenderForceTechnologyVoxel")
            .map(is_false_val)
            .unwrap_or(false);

        if fib {
            config.lighting_technology = LightingTech::FutureIsBright;
        } else if voxel {
            config.lighting_technology = LightingTech::Voxel;
        } else if fib_false && voxel_false {
            config.lighting_technology = LightingTech::ShadowMap;
        } else {
            config.lighting_technology = LightingTech::Default;
        }

        // 4. Texture Quality
        let tq_enabled = Self::get_flag_ci(parsed, "DFFlagTextureQualityOverrideEnabled")
            .map(is_true_val)
            .unwrap_or(false);
        if tq_enabled {
            if let Some(val) = Self::get_flag_ci(parsed, "DFIntTextureQualityOverride") {
                let lvl = val.as_i64().or_else(|| val.as_str().and_then(|s| s.parse().ok())).unwrap_or(0);
                config.texture_quality = match lvl {
                    1 => TextureQuality::Low,
                    2 => TextureQuality::Medium,
                    3 => TextureQuality::High,
                    _ => TextureQuality::Default,
                };
            } else {
                config.texture_quality = TextureQuality::High;
            }
        } else {
            config.texture_quality = TextureQuality::Default;
        }

        // 5. MSAA Anti-Aliasing
        if let Some(val) = Self::get_flag_ci(parsed, "FIntAntialiasingQuality") {
            let lvl = val.as_i64().or_else(|| val.as_str().and_then(|s| s.parse().ok())).unwrap_or(-1);
            config.msaa_antialiasing = match lvl {
                0 => MsaaLevel::Off,
                2 => MsaaLevel::X2,
                4 => MsaaLevel::X4,
                _ => MsaaLevel::Default,
            };
        } else {
            config.msaa_antialiasing = MsaaLevel::Default;
        }

        // 6. Disable Post-FX
        config.disable_post_fx = Self::get_flag_ci(parsed, "FFlagDisablePostFx")
            .map(is_true_val)
            .unwrap_or(false);

        // 7. Disable 3D Terrain Grass
        if let Some(val) = Self::get_flag_ci(parsed, "FIntFRMMaxGrassDistance") {
            let dist = val.as_i64().or_else(|| val.as_str().and_then(|s| s.parse().ok())).unwrap_or(150);
            config.disable_terrain_grass = dist == 0;
        } else {
            config.disable_terrain_grass = false;
        }

        // 8. Menu Style
        let chrome_disabled = Self::get_flag_ci(parsed, "FFlagEnableInGameMenuChrome")
            .map(is_false_val)
            .unwrap_or(false);
        if chrome_disabled {
            config.menu_style = MenuStyle::Classic2020;
        } else {
            config.menu_style = MenuStyle::Default;
        }

        // 9. Classic Bubble Chat
        let bubble_disabled = Self::get_flag_ci(parsed, "FFlagEnableBubbleChatFromChatService")
            .map(is_false_val)
            .unwrap_or(false);
        config.classic_bubble_chat = bubble_disabled;

        // 10. Disable Facial Animation
        let has_face_flag = Self::get_flag_ci(parsed, "FFlagDisableFaceAnim")
            .map(is_true_val)
            .unwrap_or(false);
        let has_dynamic_head_flag = Self::get_flag_ci(parsed, "DFFlagEnableDynamicHeadByDefault")
            .map(is_false_val)
            .unwrap_or(false);
        let has_facs_lod = Self::get_flag_ci(parsed, "DFIntAnimationLodFacsDistanceMin")
            .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
            .map(|n| n == 0)
            .unwrap_or(false);
        config.disable_facial_animation = has_face_flag || has_dynamic_head_flag || has_facs_lod;

        // 11. Physics Send Rate
        if let Some(val) = Self::get_flag_ci(parsed, "DFIntS2PhysicsSenderRate") {
            let rate = val.as_i64().or_else(|| val.as_str().and_then(|s| s.parse().ok())).unwrap_or(0);
            config.physics_send_rate = match rate {
                30 => PhysicsSendRate::Hz30,
                60 => PhysicsSendRate::Hz60,
                _ => PhysicsSendRate::Default,
            };
        } else {
            config.physics_send_rate = PhysicsSendRate::Default;
        }

        // 12. Network Update Delay / Prediction Mode
        if let Some(val) = Self::get_flag_ci(parsed, "DFIntMaxAcceptableUpdateDelay") {
            let delay = val.as_i64().or_else(|| val.as_str().and_then(|s| s.parse().ok())).unwrap_or(4);
            config.network_prediction_mode = if delay <= 2 {
                NetworkPredictionMode::LowLatency
            } else if delay >= 6 {
                NetworkPredictionMode::HighSmoothing
            } else {
                NetworkPredictionMode::Default
            };
        } else {
            config.network_prediction_mode = NetworkPredictionMode::Default;
        }

        // 13. High-Throughput Stream Packet Buffer (only exact 1000 MB preset value maps to the toggle;
        // custom numeric values like 50 remain preserved in config.custom_flags)
        let large_pkt_mb = Self::get_flag_ci(parsed, "DFIntLargePacketQueueSizeCutoffMB")
            .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())));
        config.high_throughput_packets = large_pkt_mb == Some(1000);

        // 14. Active 1-Click Player-Favored Boost Profile
        config.active_network_boost = Self::detect_active_network_boost_map(parsed)
            .and_then(|p| p.as_config_key().map(|s| s.to_string()));
        let boost_is_active = config.active_network_boost.is_some();

        // 15. Custom user flags (all keys not faithfully represented by an active preset,
        // excluding fake community myth flags and booster-managed keys while a 1-Click Boost profile is active)
        let mut custom = HashMap::new();
        for (key, val) in parsed {
            if Self::is_fake_community_flag(key) {
                continue;
            }
            if boost_is_active && Self::is_booster_managed_flag(key) {
                continue;
            }
            if key.eq_ignore_ascii_case("FFlagHandleAltEnterFullscreenManually") {
                if !is_false_val(val) {
                    custom.insert(
                        "FFlagHandleAltEnterFullscreenManually".to_string(),
                        val.clone(),
                    );
                }
                continue;
            }
            if Self::is_preset_value_represented_by_config(key, val, config) {
                continue;
            }
            custom.insert(key.clone(), val.clone());
        }
        config.custom_flags = custom;
    }

    /// Resolves the file path of ClientAppSettings.json for an optional `AppConfig`
    /// (honoring `pinned_player_version` and Studio-profile isolation when no Player version is resolved).
    pub fn resolve_client_app_settings_path_for_config(
        config: Option<&AppConfig>,
        version_dir: Option<&Path>,
    ) -> Option<PathBuf> {
        if let Some(dir) = version_dir {
            return Some(dir.join("ClientSettings").join("ClientAppSettings.json"));
        }
        let resolved_player = if let Some(cfg) = config {
            crate::launcher::updater::RobloxUpdater::resolve_player_version_for_launch(cfg)
        } else {
            crate::launcher::updater::RobloxUpdater::get_installed_version_fast()
        };
        if let Some((_, dir)) = resolved_player {
            return Some(dir.join("ClientSettings").join("ClientAppSettings.json"));
        }

        let dedicated_studio_active = config.map_or(false, |c| !c.studio_custom_flags.is_empty())
            || Paths::studio_flags_file().exists();
        if dedicated_studio_active {
            let oxidestrap_mod = Paths::oxidestrap_mods_client_settings_file();
            if oxidestrap_mod.exists() {
                return Some(oxidestrap_mod);
            }
            let bloxstrap_file = Paths::bloxstrap_modifications_client_settings_file();
            if bloxstrap_file.exists() {
                return Some(bloxstrap_file);
            }
            return Some(oxidestrap_mod);
        }

        let rbx_file = Paths::roblox_client_settings_file();
        if rbx_file.exists() {
            return Some(rbx_file);
        }
        let bloxstrap_file = Paths::bloxstrap_modifications_client_settings_file();
        if bloxstrap_file.exists() {
            return Some(bloxstrap_file);
        }
        let oxidestrap_mod = Paths::oxidestrap_mods_client_settings_file();
        if oxidestrap_mod.exists() {
            return Some(oxidestrap_mod);
        }
        Some(rbx_file)
    }

    /// Resolves the file path of ClientAppSettings.json
    #[allow(dead_code)]
    pub fn resolve_client_app_settings_path(version_dir: Option<&Path>) -> Option<PathBuf> {
        Self::resolve_client_app_settings_path_for_config(None, version_dir)
    }

    /// Resolves the file path of ClientAppSettings.json for Roblox Studio
    #[allow(dead_code)]
    pub fn resolve_studio_client_app_settings_path(studio_dir: Option<&Path>) -> Option<PathBuf> {
        if let Some(dir) = studio_dir {
            return Some(dir.join("ClientSettings").join("ClientAppSettings.json"));
        }
        if let Some(studio) = crate::launcher::updater::RobloxUpdater::find_local_studio() {
            return Some(studio.version_dir.join("ClientSettings").join("ClientAppSettings.json"));
        }
        let default_studio_file = Paths::roblox_studio_client_settings_file();
        if default_studio_file.exists() {
            return Some(default_studio_file);
        }
        Some(default_studio_file)
    }

    /// Generates deterministically sorted & categorized pretty JSON string from AppConfig
    pub fn generate_flags_pretty_json(config: &AppConfig) -> String {
        let flags = Self::generate_flags(config);
        let mut sorted = serde_json::Map::new();
        for (k, v) in flags {
            sorted.insert(k, v);
        }
        Self::sanitize_flags_map(&mut sorted);
        Self::format_flags_map_categorized(&sorted)
    }

    /// Loads the live ClientAppSettings.json from disk, or generates it from config if not present
    pub fn get_live_flags_json(config: &AppConfig, version_dir: Option<&Path>) -> (String, Option<PathBuf>) {
        let path_opt = Self::resolve_client_app_settings_path_for_config(Some(config), version_dir);
        let read_path = if version_dir.is_none()
            && path_opt.as_deref() == Some(Paths::roblox_client_settings_file().as_path())
            && Paths::oxidestrap_mods_client_settings_file().is_file()
        {
            Some(Paths::oxidestrap_mods_client_settings_file())
        } else {
            path_opt.clone()
        };
        if let Some(ref path) = read_path {
            if path.exists() {
                if let Ok(content) = fs::read_to_string(path) {
                    let cleaned = Self::strip_json_comments(&content);
                    if let Ok(mut parsed) = serde_json::from_str::<serde_json::Map<String, Value>>(&cleaned) {
                        Self::scrub_fake_community_flags(&mut parsed);
                        return (Self::format_flags_map_categorized(&parsed), path_opt);
                    }
                    return (content, path_opt);
                }
            }
        }
        // Fall back to generating deterministically sorted JSON from config
        let pretty = Self::generate_flags_pretty_json(config);
        (pretty, path_opt)
    }

    /// Loads the live Player or Studio FastFlags directly into a `serde_json::Map` using an
    /// optional caller-preloaded `AppState`, avoiding pretty-printing and re-parsing JSON for
    /// zero-double-parse pre-launch Crash Doctor diagnostics.
    #[allow(dead_code)]
    pub fn get_live_flags_map_with_state(
        config: &AppConfig,
        is_studio: bool,
        preloaded_state: Option<&AppState>,
    ) -> serde_json::Map<String, Value> {
        if is_studio {
            let studio_profile_path = Paths::studio_flags_file();
            if studio_profile_path.exists() {
                if let Ok(content) = fs::read_to_string(&studio_profile_path) {
                    let cleaned = Self::strip_json_comments(&content);
                    if let Ok(mut parsed) =
                        serde_json::from_str::<serde_json::Map<String, Value>>(&cleaned)
                    {
                        Self::sanitize_studio_flags_map(&mut parsed);
                        return parsed;
                    }
                }
            }

            if !config.studio_custom_flags.is_empty() {
                let mut map = serde_json::Map::new();
                for (k, v) in &config.studio_custom_flags {
                    map.insert(k.clone(), v.clone());
                }
                Self::sanitize_studio_flags_map(&mut map);
                return map;
            }

            let studio_path = match preloaded_state {
                Some(st) => crate::launcher::updater::RobloxUpdater::find_local_studio_with_state(st),
                None => crate::launcher::updater::RobloxUpdater::find_local_studio(),
            }
            .map(|s| s.version_dir.join("ClientSettings").join("ClientAppSettings.json"))
            .unwrap_or_else(Paths::roblox_studio_client_settings_file);

            if studio_path.exists() {
                if let Ok(content) = fs::read_to_string(&studio_path) {
                    let cleaned = Self::strip_json_comments(&content);
                    if let Ok(mut parsed) =
                        serde_json::from_str::<serde_json::Map<String, Value>>(&cleaned)
                    {
                        Self::sanitize_studio_flags_map(&mut parsed);
                        return parsed;
                    }
                }
            }

            let mut map: serde_json::Map<String, Value> =
                Self::generate_studio_flags(config).into_iter().collect();
            Self::sanitize_studio_flags_map(&mut map);
            return map;
        }

        let resolved_player = match preloaded_state {
            Some(st) => crate::launcher::updater::RobloxUpdater::resolve_player_version_for_launch_with_state(config, st),
            None => crate::launcher::updater::RobloxUpdater::resolve_player_version_for_launch(config),
        };
        let path_opt = if let Some((_, dir)) = resolved_player {
            Some(dir.join("ClientSettings").join("ClientAppSettings.json"))
        } else {
            let dedicated_studio_active =
                !config.studio_custom_flags.is_empty() || Paths::studio_flags_file().exists();
            if dedicated_studio_active {
                let oxidestrap_mod = Paths::oxidestrap_mods_client_settings_file();
                let bloxstrap_file = Paths::bloxstrap_modifications_client_settings_file();
                if oxidestrap_mod.exists() {
                    Some(oxidestrap_mod)
                } else if bloxstrap_file.exists() {
                    Some(bloxstrap_file)
                } else {
                    Some(oxidestrap_mod)
                }
            } else {
                let rbx_file = Paths::roblox_client_settings_file();
                let bloxstrap_file = Paths::bloxstrap_modifications_client_settings_file();
                let oxidestrap_mod = Paths::oxidestrap_mods_client_settings_file();
                if rbx_file.exists() {
                    Some(rbx_file)
                } else if bloxstrap_file.exists() {
                    Some(bloxstrap_file)
                } else if oxidestrap_mod.exists() {
                    Some(oxidestrap_mod)
                } else {
                    Some(rbx_file)
                }
            }
        };

        let read_path = if path_opt.as_deref() == Some(Paths::roblox_client_settings_file().as_path())
            && Paths::oxidestrap_mods_client_settings_file().is_file()
        {
            Some(Paths::oxidestrap_mods_client_settings_file())
        } else {
            path_opt
        };

        if let Some(ref path) = read_path {
            if path.exists() {
                if let Ok(content) = fs::read_to_string(path) {
                    let cleaned = Self::strip_json_comments(&content);
                    if let Ok(mut parsed) =
                        serde_json::from_str::<serde_json::Map<String, Value>>(&cleaned)
                    {
                        Self::scrub_fake_community_flags(&mut parsed);
                        return parsed;
                    }
                    return Self::generate_flags(config).into_iter().collect();
                }
            }
        }

        let mut map: serde_json::Map<String, Value> =
            Self::generate_flags(config).into_iter().collect();
        Self::sanitize_flags_map(&mut map);
        map
    }

    /// Validates raw JSON string, formats it, saves directly to ClientAppSettings.json, mirrors to all active locations, and synchronizes config
    pub fn save_from_json(
        json_str: &str,
        config: &mut AppConfig,
        version_dir: Option<&Path>,
    ) -> Result<(usize, PathBuf), String> {
        let cleaned = Self::strip_json_comments(json_str);
        let mut parsed: serde_json::Map<String, Value> = serde_json::from_str(&cleaned)
            .map_err(|e| format!("JSON Syntax Error: {}", e))?;

        Self::scrub_fake_community_flags(&mut parsed);
        Self::sanitize_flag_types_and_fps(&mut parsed);

        let target_path = Self::resolve_client_app_settings_path_for_config(Some(config), version_dir)
            .unwrap_or_else(Paths::roblox_client_settings_file);

        if let Some(parent) = target_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create ClientSettings directory: {}", e))?;
        }

        let formatted = Self::format_flags_map_categorized(&parsed);
        let roblox_root = Paths::roblox_client_settings_file();
        let target_formatted = if target_path == roblox_root {
            // Strip Studio-breaking flags when writing directly to Roblox root ClientSettings
            // because RobloxStudioBeta.exe 0.745+ reads %LocalAppData%\Roblox\ClientSettings\ClientAppSettings.json,
            // while preserving other raw flags (e.g. CrashDoctor-detectable renderer conflicts).
            let mut root_safe = parsed.clone();
            Self::strip_studio_breaking_flags(&mut root_safe);
            Self::format_flags_map_categorized(&root_safe)
        } else {
            formatted.clone()
        };

        crate::config::atomic_write_file(&target_path, &target_formatted)
            .map_err(|e| format!("Failed to write ClientAppSettings.json: {}", e))?;

        if version_dir.is_none() {
            // Mirror to all installed Roblox version directories so there is no stale/mismatched version
            for ver_dir in crate::launcher::updater::RobloxUpdater::get_all_installed_version_dirs() {
                let ver_settings = ver_dir.join("ClientSettings").join("ClientAppSettings.json");
                if ver_settings != target_path {
                    let _ = crate::config::atomic_write_file(&ver_settings, &formatted);
                }
            }

            // Mirror to Roblox root ClientSettings only if no dedicated Studio profile is active,
            // and always sanitize Studio-breaking flags because RobloxStudioBeta.exe 0.745+ reads %LocalAppData%\Roblox\ClientSettings\ClientAppSettings.json
            if target_path != roblox_root
                && config.studio_custom_flags.is_empty()
                && !Paths::studio_flags_file().exists()
            {
                let mut root_safe = parsed.clone();
                Self::sanitize_studio_flags_map(&mut root_safe);
                let root_formatted = Self::format_flags_map_categorized(&root_safe);
                let _ = crate::config::atomic_write_file(&roblox_root, &root_formatted);
            }

            // Mirror to Bloxstrap Modifications if Bloxstrap exists
            let bloxstrap_mod = Paths::bloxstrap_modifications_client_settings_file();
            if target_path != bloxstrap_mod && Paths::bloxstrap_dir().exists() {
                let _ = crate::config::atomic_write_file(&bloxstrap_mod, &formatted);
            }

            // Mirror to OxideStrap mods
            let oxidestrap_mod = Paths::oxidestrap_mods_client_settings_file();
            if target_path != oxidestrap_mod {
                let _ = crate::config::atomic_write_file(&oxidestrap_mod, &formatted);
            }
        }

        // Sync flags back to config presets & custom flags
        Self::sync_config_from_flags_map(&parsed, config);
        Self::sync_managed_custom_flag_keys(config);
        if version_dir.is_none() {
            let _ = config.save();
            let active_profile = config
                .active_network_boost
                .as_deref()
                .and_then(NetworkBoostProfile::from_config_key);
            let _ = crate::launcher::gpu_driver::sync_gpu_presentation_for_fps(config.target_fps);
            // Target Player XML ONLY — Player saves must NEVER mutate Studio's GlobalBasicSettings_13_Studio.xml
            let _ = Self::apply_engine_xml_boost_profile_for_target_xml_only(
                config.target_fps,
                active_profile,
                false,
            );
        }

        Ok((parsed.len(), target_path))
    }

    /// Generates the default / configured FastFlags map specifically for Roblox Studio.
    /// Once `config.studio_custom_flags` is populated, Studio runs purely from its own isolated flags
    /// so Player FPS/flag edits never bleed into Studio (and vice versa).
    pub fn generate_studio_flags(config: &AppConfig) -> HashMap<String, Value> {
        let mut flags = HashMap::new();
        if config.studio_custom_flags.is_empty() {
            let fps = if config.target_fps >= 2147483647 {
                crate::config::UNLIMITED_FPS
            } else {
                config.target_fps
            };
            flags.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(fps));
            flags.insert("FFlagTaskSchedulerLimitTargetFpsTo240".to_string(), json!("False"));
            flags.insert("FFlagTaskSchedulerLimitTargetFpsTo2402".to_string(), json!("False"));
            flags.insert("FFlagEnableRefreshRateGuard".to_string(), json!("False"));
        } else {
            for (k, v) in &config.studio_custom_flags {
                if Self::is_studio_breaking_flag(k) {
                    continue;
                }
                flags.insert(k.clone(), v.clone());
            }
        }
        flags
    }

    /// Returns true if a flag key breaks Roblox Studio's Qt6 native Win32 titlebar / swapchain
    /// (case-insensitive to match `studio_incompatible_reason`).
    pub fn is_studio_breaking_flag(key: &str) -> bool {
        key.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")
            || key.eq_ignore_ascii_case("FFlagHandleAltEnterFullscreenManually")
    }

    /// Strips Player-only fullscreen/swapchain overrides (`FFlagDebugGraphicsDisableDirect3D11`,
    /// `FFlagHandleAltEnterFullscreenManually`) that break Roblox Studio's Qt6 native Win32 title bar.
    pub fn strip_studio_breaking_flags(flags: &mut serde_json::Map<String, Value>) {
        flags.retain(|k, _| !Self::is_studio_breaking_flag(k));
    }

    /// Sanitizes Studio FastFlags map and strips Player-only fullscreen/swapchain overrides
    /// (`FFlagDebugGraphicsDisableDirect3D11`, `FFlagHandleAltEnterFullscreenManually`)
    /// that suppress or break Roblox Studio's Qt6 native Win32 top title bar (`WS_CAPTION`).
    pub fn sanitize_studio_flags_map(flags: &mut serde_json::Map<String, Value>) {
        Self::sanitize_flags_map(flags);
        Self::strip_studio_breaking_flags(flags);
    }

    /// Generates deterministically sorted & categorized pretty JSON string for Roblox Studio FastFlags
    pub fn generate_studio_flags_pretty_json(config: &AppConfig) -> String {
        let flags = Self::generate_studio_flags(config);
        let mut sorted = serde_json::Map::new();
        for (k, v) in flags {
            sorted.insert(k, v);
        }
        Self::sanitize_studio_flags_map(&mut sorted);
        Self::format_flags_map_categorized(&sorted)
    }

    /// Loads the live Roblox Studio FastFlags JSON from disk (studio_flags.json or Studio's ClientAppSettings.json),
    /// or generates a clean Studio profile if not yet created.
    pub fn get_live_studio_flags_json(config: &AppConfig, studio_dir: Option<&Path>) -> (String, Option<PathBuf>) {
        let studio_profile_path = Paths::studio_flags_file();
        let target_studio_path = Self::resolve_studio_client_app_settings_path(studio_dir)
            .or_else(|| Some(studio_profile_path.clone()));

        if studio_profile_path.exists() {
            if let Ok(content) = fs::read_to_string(&studio_profile_path) {
                let cleaned = Self::strip_json_comments(&content);
                if let Ok(mut parsed) = serde_json::from_str::<serde_json::Map<String, Value>>(&cleaned) {
                    Self::sanitize_studio_flags_map(&mut parsed);
                    return (Self::format_flags_map_categorized(&parsed), target_studio_path);
                }
            }
        }

        if !config.studio_custom_flags.is_empty() {
            let mut map = serde_json::Map::new();
            for (k, v) in &config.studio_custom_flags {
                map.insert(k.clone(), v.clone());
            }
            Self::sanitize_studio_flags_map(&mut map);
            return (Self::format_flags_map_categorized(&map), target_studio_path);
        }

        if let Some(ref path) = target_studio_path {
            if path.exists() {
                if let Ok(content) = fs::read_to_string(path) {
                    let cleaned = Self::strip_json_comments(&content);
                    if let Ok(mut parsed) = serde_json::from_str::<serde_json::Map<String, Value>>(&cleaned) {
                        Self::sanitize_studio_flags_map(&mut parsed);
                        return (Self::format_flags_map_categorized(&parsed), target_studio_path);
                    }
                }
            }
        }

        let pretty = Self::generate_studio_flags_pretty_json(config);
        (pretty, target_studio_path)
    }

    /// Applies a 1-click Zero-Downgrade Studio Boost preset to Roblox Studio FastFlags JSON.
    /// Unlocks Studio viewport FPS, keeps scheduler worker threads warm, backs off telemetry overhead,
    /// preserves all visual/graphics/rendering settings untouched, and sanitizes Studio Qt6 titlebar flags.
    pub fn apply_studio_lossless_boost_preset(
        raw_studio_json: &str,
        config: &AppConfig,
    ) -> Result<(String, usize), String> {
        let cleaned = Self::strip_json_comments(raw_studio_json);
        let mut map: serde_json::Map<String, Value> = if cleaned.trim().is_empty() {
            serde_json::Map::new()
        } else {
            serde_json::from_str(&cleaned)
                .map_err(|e| format!("Studio JSON Syntax Error: {}", e))?
        };

        let studio_fps = if config.target_fps == 0 || config.target_fps >= 2147483647 {
            crate::config::UNLIMITED_FPS
        } else {
            config.target_fps.max(120)
        };

        let preset_entries: [(&str, Value); 7] = [
            ("DFIntTaskSchedulerTargetFps", json!(studio_fps)),
            ("FFlagTaskSchedulerLimitTargetFpsTo240", json!("False")),
            ("FFlagTaskSchedulerLimitTargetFpsTo2402", json!("False")),
            ("FFlagEnableRefreshRateGuard", json!("False")),
            ("FIntTaskSchedulerThreadMin", json!(4)),
            ("DFIntRobloxTelemetryBatchedReporterTimerIntervalMs", json!(120000)),
            ("DFIntTelemetryProfilerFrequency", json!(0)),
        ];

        for (key, val) in preset_entries {
            map.retain(|k, _| !k.eq_ignore_ascii_case(key));
            map.insert(key.to_string(), val);
        }

        Self::sanitize_studio_flags_map(&mut map);
        let formatted = Self::format_flags_map_categorized(&map);
        Ok((formatted, 7))
    }

    /// Saves Roblox Studio FastFlags independently to `<StudioDir>\ClientSettings\ClientAppSettings.json`
    /// and `%LocalAppData%\OxideStrap\studio_flags.json` without modifying Roblox Player's FastFlags.
    pub fn save_studio_from_json(
        json_str: &str,
        config: &mut AppConfig,
        studio_dir: Option<&Path>,
    ) -> Result<(usize, PathBuf), String> {
        let cleaned = Self::strip_json_comments(json_str);
        let mut parsed: serde_json::Map<String, Value> = serde_json::from_str(&cleaned)
            .map_err(|e| format!("Studio JSON Syntax Error: {}", e))?;

        Self::sanitize_studio_flags_map(&mut parsed);

        let formatted = Self::format_flags_map_categorized(&parsed);

        let target_path = Self::resolve_studio_client_app_settings_path(studio_dir)
            .unwrap_or_else(Paths::roblox_studio_client_settings_file);

        if let Some(parent) = target_path.parent() {
            let _ = fs::create_dir_all(parent);
        }

        crate::config::atomic_write_file(&target_path, &formatted)
            .map_err(|e| format!("Failed to write Studio ClientAppSettings.json: {}", e))?;

        // Persist dedicated Studio profile in OxideStrap directory
        let studio_profile_file = Paths::studio_flags_file();
        let _ = crate::config::atomic_write_file(&studio_profile_file, &formatted);

        if studio_dir.is_none() {
            for s_dir in crate::launcher::updater::RobloxUpdater::get_all_installed_studio_dirs() {
                let s_settings = s_dir.join("ClientSettings").join("ClientAppSettings.json");
                if s_settings != target_path {
                    let _ = crate::config::atomic_write_file(&s_settings, &formatted);
                }
            }
        }

        let mut studio_map = HashMap::new();
        for (k, v) in &parsed {
            studio_map.insert(k.clone(), v.clone());
        }
        config.studio_custom_flags = studio_map;

        if studio_dir.is_none() {
            let _ = config.save();
        }

        Ok((parsed.len(), target_path))
    }

    /// Returns true if a flag key is a community-made fake/placebo flag or retired non-engine key
    pub fn is_fake_community_flag(key: &str) -> bool {
        key.eq_ignore_ascii_case("FFlagOptimizeNetwork")
            || key.eq_ignore_ascii_case("FFlagOptimizeNetworkTransport")
            || key.eq_ignore_ascii_case("FFlagOptimizeNetworkRouting")
    }

    /// Removes fake community-myth flags from any FastFlags JSON map
    pub fn scrub_fake_community_flags(map: &mut serde_json::Map<String, Value>) {
        map.retain(|k, _| !Self::is_fake_community_flag(k));
    }

    /// All current and historical 1-Click Engine Booster keys (excluding RenderingApi & Section 3 Graphics presets).
    /// Used to cleanly switch profiles without polluting `custom_flags` or leaving stale FRM/CSG quality locks behind.
    pub const BOOST_MANAGED_KEYS: &'static [&'static str] = &[
        // Pure Non-Visual C++ Engine Network, RakNet, Replicator, Packet, Scheduler & Telemetry Keys
        "DFIntS2PhysicsSenderRate",
        "DFIntPhysicsSenderMaxBandwidthBps",
        "DFIntPhysicsSenderMaxBandwidthBpsScaling",
        "DFIntDataSenderRate",
        "DFIntDataSenderMaxBandwidthBps",
        "DFIntTouchSenderMaxBandwidthBpsScaling",
        "DFIntConnectionMTUSize",
        "DFIntWaitOnRecvFromLoopEndedMS",
        "DFIntWaitOnUpdateNetworkLoopEndedMS",
        "DFIntRakNetLoopMs",
        "DFIntRakNetResendRttMultiple",
        "DFIntRakNetNakResendDelayMs",
        "DFIntRakNetNakResendDelayMsMax",
        "DFIntRakNetNakResendDelayRttPercent",
        "DFIntRakNetResendBufferArrayLength",
        "DFIntRaknetBandwidthPingSendEveryXSeconds",
        "DFIntRakNetClockDriftAdjustmentPerPingMillisecond",
        "DFIntClientPacketMaxDelayMs",
        "DFIntClientPacketMinMicroseconds",
        "DFIntClientPacketMaxFrameMicroseconds",
        "DFIntClientPacketHealthyAllocationPercent",
        "DFIntMaxAcceptableUpdateDelay",
        "DFIntMaxProcessPacketsStepsPerCyclic",
        "DFIntMaxProcessPacketsStepsAccumulated",
        "DFIntMaxProcessPacketsJobScaling",
        "DFIntLargePacketQueueSizeCutoffMB",
        "DFIntNetworkClusterPacketCacheNumParallelTasks",
        "DFIntRobloxTelemetryBatchedReporterTimerIntervalMs",
        "DFIntTelemetryProfilerFrequency",
        "FIntTaskSchedulerThreadMin",
        // Legacy graphics-locking or retired booster keys (scrubbed when switching/re-applying boosters)
        "DFFlagDebugPauseVoxelizer",
        "FIntDebugForceMSAASamples",
        "DFIntDebugFRMQualityLevelOverride",
        "FIntGrassMovementReducedMotionFactor",
        "DFIntCSGLevelOfDetailSwitchingDistance",
        "DFIntCSGLevelOfDetailSwitchingDistanceL12",
        "DFIntCSGLevelOfDetailSwitchingDistanceL23",
        "DFIntCSGLevelOfDetailSwitchingDistanceL34",
        "FFlagOptimizeNetwork",
        "FFlagOptimizeNetworkTransport",
        "FFlagOptimizeNetworkRouting",
        "DFIntNetworkPredictPhysFactor",
        "DFIntRakNetMaxSplitPackets",
        "DFIntReplicationVariantKickoffHoldoffTimeMs",
        "DFIntStepConcurrency",
        "FIntRuntimeMaxNumOfThreads",
    ];

    /// Returns true if a flag key is managed by the 1-Click Engine Booster profiles
    pub fn is_booster_managed_flag(key: &str) -> bool {
        Self::BOOST_MANAGED_KEYS
            .iter()
            .any(|k| k.eq_ignore_ascii_case(key))
    }

    /// Inserts 100% genuine, binary-verified Roblox C++ Engine flags (`InExe=True` in `0.746`) for the selected 1-Click profile.
    /// Strictly Rendering-API-agnostic (NEVER overrides Vulkan / Direct3D 11 / Direct3D 10) and strictly Graphics-Quality-preserving
    /// (NEVER locks `DFIntDebugFRMQualityLevelOverride`, CSG LOD, or Texture Quality so Roblox's 1-10 Graphics slider works at max fidelity).
    pub fn insert_profile_engine_flags(
        profile: NetworkBoostProfile,
        map: &mut serde_json::Map<String, Value>,
    ) -> usize {
        let mut applied_count = 0usize;
        let mut insert_boost = |key: &str, val: Value, m: &mut serde_json::Map<String, Value>| {
            m.insert(key.to_string(), val);
            applied_count += 1;
        };

        match profile {
            NetworkBoostProfile::CompetitiveHitReg => {
                // --- Physics, Touch & Client DataSender Bandwidth Uplift (4) ---
                insert_boost("DFIntS2PhysicsSenderRate", json!(60), map);
                insert_boost("DFIntPhysicsSenderMaxBandwidthBps", json!(387600), map);
                insert_boost("DFIntDataSenderMaxBandwidthBps", json!(5000000), map);
                insert_boost("DFIntTouchSenderMaxBandwidthBpsScaling", json!(10), map);

                // --- RakNet Socket Poll, 1396 MTU & Fast Loss Recovery (6) ---
                insert_boost("DFIntConnectionMTUSize", json!(1396), map);
                insert_boost("DFIntWaitOnRecvFromLoopEndedMS", json!(10), map);
                insert_boost("DFIntWaitOnUpdateNetworkLoopEndedMS", json!(10), map);
                insert_boost("DFIntRakNetResendRttMultiple", json!(2), map);
                insert_boost("DFIntRakNetNakResendDelayMs", json!(10), map);
                insert_boost("DFIntRaknetBandwidthPingSendEveryXSeconds", json!(60), map);

                // --- Packet Queue Drain & Low-Latency Replication (5) ---
                insert_boost("DFIntClientPacketMaxDelayMs", json!(1), map);
                insert_boost("DFIntMaxAcceptableUpdateDelay", json!(1), map);
                insert_boost("DFIntMaxProcessPacketsStepsPerCyclic", json!(5000), map);
                insert_boost("DFIntMaxProcessPacketsStepsAccumulated", json!(0), map);
                insert_boost("DFIntLargePacketQueueSizeCutoffMB", json!(1000), map);

                // --- Telemetry Backoff, Warm Worker Pool & Fullscreen Flip (3) ---
                insert_boost("DFIntRobloxTelemetryBatchedReporterTimerIntervalMs", json!(120000), map);
                insert_boost("FIntTaskSchedulerThreadMin", json!(4), map);
                insert_boost("FFlagHandleAltEnterFullscreenManually", json!("False"), map);
            }
            NetworkBoostProfile::MaxResponsiveness => {
                // --- Maximum Physics, Touch & 60Hz DataSender Bandwidth Uplift (6) ---
                insert_boost("DFIntS2PhysicsSenderRate", json!(60), map);
                insert_boost("DFIntPhysicsSenderMaxBandwidthBps", json!(775200), map);
                insert_boost("DFIntPhysicsSenderMaxBandwidthBpsScaling", json!(20), map);
                insert_boost("DFIntDataSenderRate", json!(60), map);
                insert_boost("DFIntDataSenderMaxBandwidthBps", json!(10000000), map);
                insert_boost("DFIntTouchSenderMaxBandwidthBpsScaling", json!(20), map);

                // --- 1ms RakNet Socket Poll, Fast NAK & Expanded Resend Ring (8) ---
                insert_boost("DFIntConnectionMTUSize", json!(1396), map);
                insert_boost("DFIntWaitOnRecvFromLoopEndedMS", json!(1), map);
                insert_boost("DFIntWaitOnUpdateNetworkLoopEndedMS", json!(1), map);
                insert_boost("DFIntRakNetLoopMs", json!(1), map);
                insert_boost("DFIntRakNetResendRttMultiple", json!(2), map);
                insert_boost("DFIntRakNetNakResendDelayMs", json!(5), map);
                insert_boost("DFIntRakNetNakResendDelayMsMax", json!(60), map);
                insert_boost("DFIntRakNetResendBufferArrayLength", json!(512), map);

                // --- Zero-Backlog Cyclic Packet Drain & Parallel Cluster Cache (10) ---
                insert_boost("DFIntClientPacketMaxDelayMs", json!(1), map);
                insert_boost("DFIntClientPacketMinMicroseconds", json!(500), map);
                insert_boost("DFIntClientPacketMaxFrameMicroseconds", json!(4000), map);
                insert_boost("DFIntClientPacketHealthyAllocationPercent", json!(20), map);
                insert_boost("DFIntMaxAcceptableUpdateDelay", json!(1), map);
                insert_boost("DFIntMaxProcessPacketsStepsPerCyclic", json!(10000), map);
                insert_boost("DFIntMaxProcessPacketsStepsAccumulated", json!(0), map);
                insert_boost("DFIntMaxProcessPacketsJobScaling", json!(20000), map);
                insert_boost("DFIntLargePacketQueueSizeCutoffMB", json!(1000), map);
                insert_boost("DFIntNetworkClusterPacketCacheNumParallelTasks", json!(8), map);

                // --- Telemetry Suppression, Warm Scheduler Pool & Fullscreen Flip (4) ---
                insert_boost("DFIntRobloxTelemetryBatchedReporterTimerIntervalMs", json!(120000), map);
                insert_boost("DFIntTelemetryProfilerFrequency", json!(0), map);
                insert_boost("FIntTaskSchedulerThreadMin", json!(4), map);
                insert_boost("FFlagHandleAltEnterFullscreenManually", json!("False"), map);
            }
            NetworkBoostProfile::SmoothAntiJitter => {
                // --- High-Headroom Sender & 1000 MB Replication Stream Buffer (4) ---
                insert_boost("DFIntS2PhysicsSenderRate", json!(60), map);
                insert_boost("DFIntPhysicsSenderMaxBandwidthBps", json!(387600), map);
                insert_boost("DFIntDataSenderMaxBandwidthBps", json!(5000000), map);
                insert_boost("DFIntLargePacketQueueSizeCutoffMB", json!(1000), map);

                // --- Paced Packet Burst Absorption & Interpolation Smoothing (5) ---
                insert_boost("DFIntMaxAcceptableUpdateDelay", json!(8), map);
                insert_boost("DFIntClientPacketMaxDelayMs", json!(4), map);
                insert_boost("DFIntClientPacketHealthyAllocationPercent", json!(50), map);
                insert_boost("DFIntMaxProcessPacketsStepsPerCyclic", json!(2500), map);
                insert_boost("DFIntMaxProcessPacketsStepsAccumulated", json!(15), map);

                // --- RakNet Clock-Drift Lock & Jitter Loss Smoothing (4) ---
                insert_boost("DFIntRakNetLoopMs", json!(1), map);
                insert_boost("DFIntRakNetNakResendDelayMs", json!(10), map);
                insert_boost("DFIntRakNetNakResendDelayRttPercent", json!(50), map);
                insert_boost("DFIntRakNetClockDriftAdjustmentPerPingMillisecond", json!(100), map);

                // --- Telemetry Backoff, Warm Scheduler Pool & Fullscreen Flip (3) ---
                insert_boost("DFIntRobloxTelemetryBatchedReporterTimerIntervalMs", json!(120000), map);
                insert_boost("FIntTaskSchedulerThreadMin", json!(4), map);
                insert_boost("FFlagHandleAltEnterFullscreenManually", json!("False"), map);
            }
            NetworkBoostProfile::VanillaDefault => {}
        }

        applied_count
    }

    /// Applies a one-click Player-Favored Engine, Replication & Latency Tuning bundle to the JSON editor and AppConfig.
    /// Strictly preserves the user's chosen `RenderingApi` (`Vulkan`, `Direct3D 11`, `Direct3D 10`, `Automatic`)
    /// and all Graphics/Visual settings (`TextureQuality`, `LightingTech`, `MsaaLevel`, `disable_terrain_grass`, `disable_post_fx`).
    pub fn apply_network_boost_profile(
        raw_json: &str,
        config: &mut AppConfig,
        profile: NetworkBoostProfile,
    ) -> Result<(String, usize), String> {
        let cleaned = Self::strip_json_comments(raw_json);
        let mut map: serde_json::Map<String, Value> = if cleaned.trim().is_empty() {
            serde_json::Map::new()
        } else {
            serde_json::from_str(&cleaned).map_err(|e| format!("Invalid JSON: {}", e))?
        };

        // Clear all booster keys + legacy FRM/CSG quality locks + fake myth keys so switching profiles leaves zero stale keys
        map.retain(|k, _| !Self::is_booster_managed_flag(k));
        config
            .custom_flags
            .retain(|k, _| !Self::is_booster_managed_flag(k));

        let applied_count = Self::insert_profile_engine_flags(profile, &mut map);

        match profile {
            NetworkBoostProfile::CompetitiveHitReg => {
                config.physics_send_rate = PhysicsSendRate::Hz60;
                config.network_prediction_mode = NetworkPredictionMode::LowLatency;
                config.high_throughput_packets = true;
                config.high_priority_process = true;
                config.high_res_timer_enabled = true;
                config.active_network_boost = Some("CompetitiveHitReg".to_string());
            }
            NetworkBoostProfile::MaxResponsiveness => {
                config.physics_send_rate = PhysicsSendRate::Hz60;
                config.network_prediction_mode = NetworkPredictionMode::LowLatency;
                config.high_throughput_packets = true;
                config.high_priority_process = true;
                config.high_res_timer_enabled = true;
                config.active_network_boost = Some("MaxResponsiveness".to_string());
            }
            NetworkBoostProfile::SmoothAntiJitter => {
                config.physics_send_rate = PhysicsSendRate::Hz60;
                config.network_prediction_mode = NetworkPredictionMode::HighSmoothing;
                config.high_throughput_packets = true;
                config.high_res_timer_enabled = true;
                config.active_network_boost = Some("SmoothAntiJitter".to_string());
            }
            NetworkBoostProfile::VanillaDefault => {
                config.physics_send_rate = PhysicsSendRate::Default;
                config.network_prediction_mode = NetworkPredictionMode::Default;
                config.high_throughput_packets = false;
                config.active_network_boost = None;
            }
        }

        Self::sanitize_flags_map(&mut map);
        Self::sync_config_from_flags_map(&map, config);
        config.active_network_boost = profile.as_config_key().map(|s| s.to_string());

        let formatted = Self::format_flags_map_categorized(&map);

        Ok((formatted, applied_count))
    }

    /// Detects which one-click Player-Favored Engine Boost profile is currently active in a parsed FastFlags map
    pub fn detect_active_network_boost_map(map: &serde_json::Map<String, Value>) -> Option<NetworkBoostProfile> {
        let as_int = |key: &str| -> Option<i64> {
            Self::get_flag_ci(map, key)
                .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())))
        };

        if as_int("FIntTaskSchedulerThreadMin") != Some(4) {
            return None;
        }

        if as_int("DFIntWaitOnRecvFromLoopEndedMS") == Some(1)
            && as_int("DFIntMaxProcessPacketsStepsPerCyclic") == Some(10000)
        {
            return Some(NetworkBoostProfile::MaxResponsiveness);
        }

        if as_int("DFIntMaxAcceptableUpdateDelay") == Some(8)
            && as_int("DFIntRakNetClockDriftAdjustmentPerPingMillisecond") == Some(100)
        {
            return Some(NetworkBoostProfile::SmoothAntiJitter);
        }

        if as_int("DFIntWaitOnRecvFromLoopEndedMS") == Some(10)
            && as_int("DFIntConnectionMTUSize") == Some(1396)
        {
            return Some(NetworkBoostProfile::CompetitiveHitReg);
        }

        None
    }

    /// Detects which one-click Player-Favored Engine Boost profile is currently active in the JSON editor
    pub fn detect_active_network_boost(raw_json: &str) -> Option<NetworkBoostProfile> {
        let cleaned = Self::strip_json_comments(raw_json);
        let map: serde_json::Map<String, Value> = serde_json::from_str(&cleaned).ok()?;
        Self::detect_active_network_boost_map(&map)
    }

    /// Appends and merges flags from an imported JSON string into existing JSON string.
    /// Handles both flat `{"FFlag...": val}` and nested `{"ClientAppSettings": {"FFlag...": val}}`.
    pub fn append_flags_from_json(existing_json_str: &str, imported_json_str: &str) -> Result<(String, usize), String> {
        let cleaned_existing = Self::strip_json_comments(existing_json_str);
        let mut existing_map: serde_json::Map<String, Value> = if cleaned_existing.trim().is_empty() {
            serde_json::Map::new()
        } else {
            serde_json::from_str(&cleaned_existing)
                .map_err(|e| format!("Invalid existing JSON syntax: {}", e))?
        };

        let imported_map = Self::parse_imported_flags_object(imported_json_str)?;

        let mut appended_count = 0;
        for (k, v) in imported_map {
            existing_map.insert(k, v);
            appended_count += 1;
        }

        let formatted = Self::format_flags_map_categorized(&existing_map);

        Ok((formatted, appended_count))
    }

    /// Reads an external JSON file and appends its flags into the current JSON editor content.
    pub fn append_flags_from_file(existing_json_str: &str, file_path: &Path) -> Result<(String, usize), String> {
        let content = fs::read_to_string(file_path)
            .map_err(|e| format!("Failed to read file {:?}: {}", file_path, e))?;
        Self::append_flags_from_json(existing_json_str, &content)
    }

    fn parse_imported_flags_object(imported_json_str: &str) -> Result<serde_json::Map<String, Value>, String> {
        let cleaned_imported = Self::strip_json_comments(imported_json_str);
        let imported_val: Value = serde_json::from_str(&cleaned_imported)
            .map_err(|e| format!("Invalid imported JSON syntax: {}", e))?;

        match imported_val {
            Value::Object(map) => {
                // If it contains a nested ClientAppSettings wrapper, unpack it
                if let Some(Value::Object(nested)) = map.get("ClientAppSettings") {
                    Ok(nested.clone())
                } else {
                    Ok(map)
                }
            }
            _ => Err("Imported JSON must be a JSON object ({...})".to_string()),
        }
    }

    /// Parses a raw FastFlags JSON string (stripping `//` comments) into a map,
    /// treating an empty/whitespace-only string as an empty map while surfacing syntax errors.
    pub fn parse_flags_map_lenient(raw_json: &str) -> Result<serde_json::Map<String, Value>, String> {
        let cleaned = Self::strip_json_comments(raw_json);
        if cleaned.trim().is_empty() {
            Ok(serde_json::Map::new())
        } else {
            serde_json::from_str::<serde_json::Map<String, Value>>(&cleaned)
                .map_err(|e| format!("JSON syntax error: {}", e))
        }
    }

    /// Computes a deterministic preview diff between the current editor JSON and an imported JSON string
    /// without mutating either input. Returns `Err` if either JSON string has invalid syntax.
    pub fn preview_import_merge(
        existing_json_str: &str,
        imported_json_str: &str,
    ) -> Result<FastFlagImportDiff, String> {
        let existing_map = Self::parse_flags_map_lenient(existing_json_str)
            .map_err(|e| format!("Current editor {}", e))?;
        let imported_map = Self::parse_imported_flags_object(imported_json_str)?;

        let sorted_imported: BTreeMap<String, Value> = imported_map.into_iter().collect();
        let imported_count = sorted_imported.len();

        let mut merged_map = existing_map.clone();
        let mut added = Vec::new();
        let mut modified = Vec::new();
        let mut unchanged_count = 0usize;

        for (k, new_val) in sorted_imported {
            match existing_map.get(&k) {
                None => {
                    added.push((k.clone(), new_val.clone()));
                }
                Some(old_val) if old_val != &new_val => {
                    modified.push(FastFlagDiffChange {
                        key: k.clone(),
                        old_value: old_val.clone(),
                        new_value: new_val.clone(),
                    });
                }
                Some(_) => {
                    unchanged_count += 1;
                }
            }
            merged_map.insert(k, new_val);
        }

        let merged_json = Self::format_flags_map_categorized(&merged_map);
        Ok(FastFlagImportDiff {
            added,
            modified,
            removed: Vec::new(),
            unchanged_count,
            merged_json,
            imported_count,
        })
    }

    /// Reads an external JSON file and computes a preview diff against `existing_json_str`.
    pub fn preview_import_merge_from_file(
        existing_json_str: &str,
        file_path: &Path,
    ) -> Result<FastFlagImportDiff, String> {
        let content = fs::read_to_string(file_path)
            .map_err(|e| format!("Failed to read file {:?}: {}", file_path, e))?;
        Self::preview_import_merge(existing_json_str, &content)
    }

    /// Returns `Some(reason)` if a FastFlag key is incompatible with Roblox Studio
    /// (breaks Studio Qt6 titlebar/swapchain, is a fake community myth flag, deprecated/crash-prone,
    /// or is a Player-only UI/input flag).
    pub fn studio_incompatible_reason(key: &str) -> Option<&'static str> {
        if Self::is_studio_breaking_flag(key) {
            return Some("Breaks Roblox Studio Qt6 titlebar / swapchain");
        }
        let lower = key.to_ascii_lowercase();
        if Self::is_fake_community_flag(key) {
            return Some("Fake/placebo community flag");
        }
        if matches!(
            lower.as_str(),
            "fflagdebuggraphicspreferopengl"
                | "fflagdebuggraphicsprefermetal"
                | "fflagdebugdisablegpucrashhandling"
                | "fflagdebugforcevulkansurface"
        ) {
            return Some("Deprecated/crash-prone or non-Windows graphics flag");
        }
        const PLAYER_ONLY_SUBSTRINGS: &[&str] = &[
            "ingamemenu",
            "newigmindua",
            "bubblechat",
            "voicechat",
            "spatialaudio",
            "playergui",
            "gamepad",
            "touch",
        ];
        if PLAYER_ONLY_SUBSTRINGS.iter().any(|kw| lower.contains(kw)) {
            return Some("Player-only UI/input flag");
        }
        None
    }

    #[inline]
    fn is_studio_only_keyword(lower: &str) -> bool {
        const STUDIO_ONLY_SUBSTRINGS: &[&str] = &[
            "studio",
            "ribbon",
            "scripteditor",
            "pluginmanager",
            "debugger",
            "robloxplugin",
        ];
        STUDIO_ONLY_SUBSTRINGS.iter().any(|kw| lower.contains(kw))
    }

    #[inline]
    fn player_incompatible_reason_post_catalog(key: &str, lower: &str) -> Option<&'static str> {
        if Self::is_fake_community_flag(key) {
            return Some("Fake/placebo community flag");
        }
        if matches!(
            lower,
            "fflagdebuggraphicspreferopengl"
                | "fflagdebuggraphicsprefermetal"
                | "fflagdebugdisablegpucrashhandling"
                | "fflagdebugforcevulkansurface"
        ) {
            return Some("Deprecated/crash-prone or non-Windows graphics flag");
        }
        None
    }

    #[allow(dead_code)]
    fn collect_studio_scoped_matches_for_keys<'a, I>(
        items: &[OnlineFlagItem],
        candidate_keys: I,
    ) -> HashSet<String>
    where
        I: IntoIterator<Item = &'a str>,
    {
        let mut wanted: HashSet<String> = HashSet::new();
        for key in candidate_keys {
            let lower = key.to_ascii_lowercase();
            if !Self::is_studio_only_keyword(&lower) {
                wanted.insert(lower);
            }
        }
        if wanted.is_empty() {
            return HashSet::new();
        }

        let mut matched = HashSet::new();
        let mut scratch = String::with_capacity(64);
        for item in items {
            if item.scope != FlagScope::Studio {
                continue;
            }
            scratch.clear();
            scratch.push_str(&item.name);
            scratch.make_ascii_lowercase();
            if wanted.contains(scratch.as_str()) {
                matched.insert(scratch.clone());
                if matched.len() == wanted.len() {
                    break;
                }
            }
        }
        matched
    }

    /// Returns `Some(reason)` if a FastFlag key is incompatible with Roblox Player
    /// (Studio-only ribbon/debugger/scripteditor/plugin keywords, Studio-scoped catalog flag,
    /// fake myth flag, or deprecated/crash-prone graphics flag).
    #[allow(dead_code)]
    pub fn player_incompatible_reason(
        key: &str,
        catalog: Option<&[OnlineFlagItem]>,
    ) -> Option<&'static str> {
        let lower = key.to_ascii_lowercase();
        if Self::is_studio_only_keyword(&lower) {
            return Some("Studio-only flag");
        }
        if let Some(items) = catalog {
            if items.len() > 256 {
                if let Ok(idx) = items.binary_search_by(|item| item.name.as_str().cmp(key)) {
                    if items[idx].scope == FlagScope::Studio {
                        return Some("Studio-scoped catalog flag");
                    }
                }
            }
            if items
                .iter()
                .any(|item| item.scope == FlagScope::Studio && item.name.eq_ignore_ascii_case(key))
            {
                return Some("Studio-scoped catalog flag");
            }
        }
        Self::player_incompatible_reason_post_catalog(key, &lower)
    }

    /// O(log N) variant of `player_incompatible_reason` backed by `CompactFlagCatalog`.
    pub fn player_incompatible_reason_compact(
        key: &str,
        catalog: Option<&CompactFlagCatalog>,
    ) -> Option<&'static str> {
        let lower = key.to_ascii_lowercase();
        if Self::is_studio_only_keyword(&lower) {
            return Some("Studio-only flag");
        }
        if let Some(compact) = catalog {
            if compact.has_studio_scope_ci(key) {
                return Some("Studio-scoped catalog flag");
            }
        }
        Self::player_incompatible_reason_post_catalog(key, &lower)
    }

    fn compute_player_studio_diff_with<F>(
        player_map: &serde_json::Map<String, Value>,
        studio_map: &serde_json::Map<String, Value>,
        mut player_incompat: F,
    ) -> FlagSyncDiffReport
    where
        F: FnMut(&str) -> Option<&'static str>,
    {
        let mut all_keys = BTreeSet::new();
        for k in player_map.keys() {
            all_keys.insert(k.clone());
        }
        for k in studio_map.keys() {
            all_keys.insert(k.clone());
        }

        let mut report = FlagSyncDiffReport::default();
        for key in all_keys {
            let p_val = player_map.get(&key).cloned();
            let s_val = studio_map.get(&key).cloned();
            let status = match (&p_val, &s_val) {
                (Some(pv), Some(sv)) if pv == sv => {
                    report.same_count += 1;
                    FlagSyncDiffStatus::Same
                }
                (Some(_), Some(_)) => {
                    report.different_count += 1;
                    FlagSyncDiffStatus::Different
                }
                (Some(_), None) => {
                    report.only_player_count += 1;
                    FlagSyncDiffStatus::OnlyInPlayer
                }
                (None, Some(_)) => {
                    report.only_studio_count += 1;
                    FlagSyncDiffStatus::OnlyInStudio
                }
                (None, None) => continue,
            };

            let incompatible_for_studio = if p_val.is_some() {
                Self::studio_incompatible_reason(&key)
            } else {
                None
            };
            let incompatible_for_player = if s_val.is_some() {
                player_incompat(&key)
            } else {
                None
            };

            if incompatible_for_studio.is_some() {
                report.excluded_for_studio_count += 1;
            }
            if incompatible_for_player.is_some() {
                report.excluded_for_player_count += 1;
            }

            report.entries.push(FlagSyncDiffEntry {
                key,
                status,
                player_value: p_val,
                studio_value: s_val,
                incompatible_for_studio,
                incompatible_for_player,
            });
        }
        report
    }

    /// Computes a sorted side-by-side diff report comparing live Player vs Studio FastFlag maps.
    /// Uses a single-pass O(K + N) Studio-scope lookup when `catalog` has >256 entries,
    /// avoiding O(K * N) repeated linear scans across 29,000+ flags.
    #[allow(dead_code)]
    pub fn compute_player_studio_diff(
        player_map: &serde_json::Map<String, Value>,
        studio_map: &serde_json::Map<String, Value>,
        catalog: Option<&[OnlineFlagItem]>,
    ) -> FlagSyncDiffReport {
        if let Some(items) = catalog {
            if items.len() > 256 {
                let matched_studio = Self::collect_studio_scoped_matches_for_keys(
                    items,
                    studio_map.keys().map(String::as_str),
                );
                return Self::compute_player_studio_diff_with(player_map, studio_map, |key| {
                    let lower = key.to_ascii_lowercase();
                    if Self::is_studio_only_keyword(&lower) {
                        return Some("Studio-only flag");
                    }
                    if matched_studio.contains(lower.as_str()) {
                        return Some("Studio-scoped catalog flag");
                    }
                    Self::player_incompatible_reason_post_catalog(key, &lower)
                });
            }
        }
        Self::compute_player_studio_diff_with(player_map, studio_map, |key| {
            Self::player_incompatible_reason(key, catalog)
        })
    }

    /// O(K log N) zero-allocation side-by-side diff report backed by `CompactFlagCatalog`.
    pub fn compute_player_studio_diff_compact(
        player_map: &serde_json::Map<String, Value>,
        studio_map: &serde_json::Map<String, Value>,
        catalog: Option<&CompactFlagCatalog>,
    ) -> FlagSyncDiffReport {
        Self::compute_player_studio_diff_with(player_map, studio_map, |key| {
            Self::player_incompatible_reason_compact(key, catalog)
        })
    }

    /// Copies compatible FastFlags from `player_map` into `studio_map` (either selected keys or all keys),
    /// skipping Studio-incompatible keys and sanitizing the destination map.
    pub fn sync_player_to_studio_map(
        player_map: &serde_json::Map<String, Value>,
        studio_map: &mut serde_json::Map<String, Value>,
        selected_keys: Option<&[String]>,
    ) -> FlagSyncCopyResult {
        let mut result = FlagSyncCopyResult::default();
        let keys_to_visit: Vec<String> = match selected_keys {
            Some(sel) => sel.to_vec(),
            None => player_map.keys().cloned().collect::<BTreeSet<_>>().into_iter().collect(),
        };

        for key in keys_to_visit {
            let Some(val) = player_map.get(&key) else {
                continue;
            };
            if let Some(reason) = Self::studio_incompatible_reason(&key) {
                result.skipped_incompatible.push((key, reason));
                continue;
            }
            studio_map.insert(key.clone(), val.clone());
            result.copied_keys.push(key);
        }

        Self::sanitize_studio_flags_map(studio_map);
        Self::scrub_fake_community_flags(studio_map);
        result
    }

    fn sync_studio_to_player_map_with<F>(
        studio_map: &serde_json::Map<String, Value>,
        player_map: &mut serde_json::Map<String, Value>,
        keys_to_visit: Vec<String>,
        mut player_incompat: F,
    ) -> FlagSyncCopyResult
    where
        F: FnMut(&str) -> Option<&'static str>,
    {
        let mut result = FlagSyncCopyResult::default();
        for key in keys_to_visit {
            let Some(val) = studio_map.get(&key) else {
                continue;
            };
            if let Some(reason) = player_incompat(&key) {
                result.skipped_incompatible.push((key, reason));
                continue;
            }
            player_map.insert(key.clone(), val.clone());
            result.copied_keys.push(key);
        }

        Self::sanitize_flags_map(player_map);
        Self::scrub_fake_community_flags(player_map);
        result
    }

    /// Copies compatible FastFlags from `studio_map` into `player_map` (either selected keys or all keys),
    /// skipping Player-incompatible keys and sanitizing the destination map.
    #[allow(dead_code)]
    pub fn sync_studio_to_player_map(
        studio_map: &serde_json::Map<String, Value>,
        player_map: &mut serde_json::Map<String, Value>,
        selected_keys: Option<&[String]>,
        catalog: Option<&[OnlineFlagItem]>,
    ) -> FlagSyncCopyResult {
        let keys_to_visit: Vec<String> = match selected_keys {
            Some(sel) => sel.to_vec(),
            None => studio_map.keys().cloned().collect::<BTreeSet<_>>().into_iter().collect(),
        };

        if let Some(items) = catalog {
            if items.len() > 256 {
                let matched_studio = Self::collect_studio_scoped_matches_for_keys(
                    items,
                    keys_to_visit.iter().map(String::as_str),
                );
                return Self::sync_studio_to_player_map_with(
                    studio_map,
                    player_map,
                    keys_to_visit,
                    |key| {
                        let lower = key.to_ascii_lowercase();
                        if Self::is_studio_only_keyword(&lower) {
                            return Some("Studio-only flag");
                        }
                        if matched_studio.contains(lower.as_str()) {
                            return Some("Studio-scoped catalog flag");
                        }
                        Self::player_incompatible_reason_post_catalog(key, &lower)
                    },
                );
            }
        }

        Self::sync_studio_to_player_map_with(studio_map, player_map, keys_to_visit, |key| {
            Self::player_incompatible_reason(key, catalog)
        })
    }

    /// O(K log N) variant of `sync_studio_to_player_map` backed by `CompactFlagCatalog`.
    pub fn sync_studio_to_player_map_compact(
        studio_map: &serde_json::Map<String, Value>,
        player_map: &mut serde_json::Map<String, Value>,
        selected_keys: Option<&[String]>,
        catalog: Option<&CompactFlagCatalog>,
    ) -> FlagSyncCopyResult {
        let keys_to_visit: Vec<String> = match selected_keys {
            Some(sel) => sel.to_vec(),
            None => studio_map.keys().cloned().collect::<BTreeSet<_>>().into_iter().collect(),
        };
        Self::sync_studio_to_player_map_with(studio_map, player_map, keys_to_visit, |key| {
            Self::player_incompatible_reason_compact(key, catalog)
        })
    }

    /// Prettifies and organizes a FastFlags JSON string by logical category (FPS, Network, Graphics, Lighting, Interface, Custom)
    /// while producing 100% standard RFC 8259 JSON that loads natively into Roblox and ClientAppSettings.json.
    pub fn format_json(raw_json: &str) -> Result<String, String> {
        let cleaned = Self::strip_json_comments(raw_json);
        let parsed: Value = serde_json::from_str(&cleaned)
            .map_err(|e| format!("Invalid JSON: {}", e))?;
        if let Value::Object(map) = parsed {
            Ok(Self::format_flags_map_categorized(&map))
        } else {
            serde_json::to_string_pretty(&parsed)
                .map_err(|e| format!("Format error: {}", e))
        }
    }

    fn acquire_roblox_xml_lock() -> Option<RobloxXmlLock> {
        RobloxXmlLock::try_acquire()
    }

    #[cfg(test)]
    fn update_global_basic_settings_in_root(
        target_fps: u32,
        roblox_root: &Path,
    ) -> std::io::Result<()> {
        let settings_path = roblox_root.join("GlobalBasicSettings_13.xml");
        let res = Self::update_global_basic_settings_at(target_fps, &settings_path);

        let studio_settings_path = roblox_root.join("GlobalBasicSettings_13_Studio.xml");
        if studio_settings_path.is_file() {
            let _ = Self::update_global_basic_settings_at(target_fps, &studio_settings_path);
        }

        res
    }

    fn update_global_basic_settings_for_target_in_root(
        target_fps: u32,
        is_studio: bool,
        roblox_root: &Path,
    ) -> std::io::Result<()> {
        let filename = if is_studio {
            "GlobalBasicSettings_13_Studio.xml"
        } else {
            "GlobalBasicSettings_13.xml"
        };
        let path = roblox_root.join(filename);
        if !path.is_file() {
            return Ok(());
        }
        Self::update_global_basic_settings_at(target_fps, &path)
    }

    /// Synchronizes ONLY the target XML (`GlobalBasicSettings_13.xml` for Player,
    /// `GlobalBasicSettings_13_Studio.xml` for Studio) without running GPU presentation sync.
    /// Skips touching the XML while the target Roblox process is running or if the XML does not exist.
    #[allow(dead_code)]
    pub fn update_global_basic_settings_for_target_xml_only(
        target_fps: u32,
        is_studio: bool,
    ) -> std::io::Result<()> {
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return Ok(());
        }
        if is_studio {
            if crate::launcher::process::is_roblox_studio_running() {
                return Ok(());
            }
        } else if crate::launcher::process::is_roblox_running() {
            return Ok(());
        }

        Self::update_global_basic_settings_for_target_in_root(
            target_fps,
            is_studio,
            &Paths::roblox_dir(),
        )
    }

    /// Synchronizes Roblox's native GlobalBasicSettings_13.xml (and Studio's GlobalBasicSettings_13_Studio.xml)
    /// without re-running per-application GPU VSync / DirectX presentation sync.
    /// Independently skips Player XML while Player is running and Studio XML while Studio is running.
    pub fn update_global_basic_settings_xml_only(target_fps: u32) -> std::io::Result<()> {
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return Ok(());
        }

        let root = Paths::roblox_dir();
        let mut res = Ok(());
        if !crate::launcher::process::is_roblox_running() {
            res = Self::update_global_basic_settings_for_target_in_root(target_fps, false, &root);
        }
        if !crate::launcher::process::is_roblox_studio_running() {
            let _ = Self::update_global_basic_settings_for_target_in_root(target_fps, true, &root);
        }
        res
    }

    /// Synchronizes Roblox's native GlobalBasicSettings_13.xml (and Studio's GlobalBasicSettings_13_Studio.xml)
    /// plus per-application GPU VSync / DirectX presentation overrides so target FPS above monitor Hz is respected.
    #[allow(dead_code)]
    pub fn update_global_basic_settings(target_fps: u32) -> std::io::Result<()> {
        let _ = crate::launcher::gpu_driver::sync_gpu_presentation_for_fps(target_fps);
        Self::update_global_basic_settings_xml_only(target_fps)
    }

    #[cfg(test)]
    fn apply_engine_xml_boost_profile_in_root(
        target_fps: u32,
        profile: Option<NetworkBoostProfile>,
        roblox_root: &Path,
    ) -> std::io::Result<()> {
        let settings_path = roblox_root.join("GlobalBasicSettings_13.xml");
        let res = Self::apply_engine_xml_boost_profile_at(target_fps, profile, &settings_path);

        let studio_settings_path = roblox_root.join("GlobalBasicSettings_13_Studio.xml");
        if studio_settings_path.is_file() {
            let _ = Self::apply_engine_xml_boost_profile_at(target_fps, profile, &studio_settings_path);
        }

        res
    }

    fn apply_engine_xml_boost_profile_for_target_in_root(
        target_fps: u32,
        profile: Option<NetworkBoostProfile>,
        is_studio: bool,
        roblox_root: &Path,
    ) -> std::io::Result<()> {
        let filename = if is_studio {
            "GlobalBasicSettings_13_Studio.xml"
        } else {
            "GlobalBasicSettings_13.xml"
        };
        let path = roblox_root.join(filename);
        if !path.is_file() {
            return Ok(());
        }
        Self::apply_engine_xml_boost_profile_at(target_fps, profile, &path)
    }

    /// Applies native `UserGameSettings` engine optimizations ONLY to the target XML
    /// (`GlobalBasicSettings_13.xml` for Player, `GlobalBasicSettings_13_Studio.xml` for Studio)
    /// without re-running per-application GPU presentation sync.
    /// Skips touching the XML while the target Roblox process is running or if the XML does not exist.
    #[allow(dead_code)]
    pub fn apply_engine_xml_boost_profile_for_target_xml_only(
        target_fps: u32,
        profile: Option<NetworkBoostProfile>,
        is_studio: bool,
    ) -> std::io::Result<()> {
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return Ok(());
        }
        if is_studio {
            if crate::launcher::process::is_roblox_studio_running() {
                return Ok(());
            }
        } else if crate::launcher::process::is_roblox_running() {
            return Ok(());
        }

        Self::apply_engine_xml_boost_profile_for_target_in_root(
            target_fps,
            profile,
            is_studio,
            &Paths::roblox_dir(),
        )
    }

    /// Applies native `GlobalBasicSettings_13.xml` `UserGameSettings` engine optimizations
    /// without re-running per-application GPU presentation sync (for callers that already ran GPU sync).
    /// Independently skips Player XML while Player is running and Studio XML while Studio is running.
    pub fn apply_engine_xml_boost_profile_xml_only(
        target_fps: u32,
        profile: Option<NetworkBoostProfile>,
    ) -> std::io::Result<()> {
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return Ok(());
        }

        let root = Paths::roblox_dir();
        let mut res = Ok(());
        if !crate::launcher::process::is_roblox_running() {
            res = Self::apply_engine_xml_boost_profile_for_target_in_root(
                target_fps, profile, false, &root,
            );
        }
        if !crate::launcher::process::is_roblox_studio_running() {
            let _ = Self::apply_engine_xml_boost_profile_for_target_in_root(
                target_fps, profile, true, &root,
            );
        }
        res
    }

    /// Applies native `GlobalBasicSettings_13.xml` `UserGameSettings` engine optimizations
    /// (`FramerateCap`, `GraphicsOptimizationMode`, `MicroProfilerWebServerEnabled`,
    /// `OnScreenProfilerEnabled`) plus DirectX presentation tuning for the active 1-Click
    /// Player-Favored Boost profile.
    #[allow(dead_code)]
    pub fn apply_engine_xml_boost_profile(
        target_fps: u32,
        profile: Option<NetworkBoostProfile>,
    ) -> std::io::Result<()> {
        let _ = crate::launcher::gpu_driver::sync_gpu_presentation_for_fps(target_fps);
        Self::apply_engine_xml_boost_profile_xml_only(target_fps, profile)
    }

    /// Locates the inner `<Properties>...</Properties>` byte span belonging strictly to
    /// `<Item class="UserGameSettings">` inside a complete `<roblox>...</roblox>` document.
    /// Returns `None` for empty, truncated, or structurally invalid XML.
    fn find_user_game_settings_properties_span(xml: &str) -> Option<(usize, usize)> {
        let roblox_open = xml.find("<roblox")?;
        let roblox_close = xml.rfind("</roblox>")?;
        if roblox_close <= roblox_open {
            return None;
        }
        let body = &xml[roblox_open..roblox_close];

        let item_rel = body.find("<Item class=\"UserGameSettings\"")?;
        let item_start = roblox_open + item_rel;
        let item_tag_end_rel = xml[item_start..roblox_close].find('>')?;
        let item_tag_end = item_start + item_tag_end_rel;
        // Reject self-closing `<Item class="UserGameSettings" .../>`
        if xml[item_start..item_tag_end].trim_end().ends_with('/') {
            return None;
        }
        let after_item_tag = item_tag_end + 1;

        let props_rel = xml[after_item_tag..roblox_close].find("<Properties>")?;
        let props_open = after_item_tag + props_rel;
        // Ensure no nested/sibling <Item> precedes UserGameSettings's <Properties>
        if xml[after_item_tag..props_open].contains("<Item") {
            return None;
        }
        let props_inner_start = props_open + "<Properties>".len();

        let props_close_rel = xml[props_inner_start..roblox_close].find("</Properties>")?;
        let props_close = props_inner_start + props_close_rel;
        let after_props_close = props_close + "</Properties>".len();

        // Require matching `</Item>` before `</roblox>`
        let item_close_rel = xml[after_props_close..roblox_close].find("</Item>")?;
        let item_close = after_props_close + item_close_rel;
        if item_close < after_props_close || item_close >= roblox_close {
            return None;
        }

        Some((props_inner_start, props_close))
    }

    /// Validates that `xml` is a complete, non-truncated Roblox `UserGameSettings` document
    /// containing `<roblox`, `<Item class="UserGameSettings"`, `<Properties>`, `</Properties>`,
    /// `</Item>`, and `</roblox>` in valid order.
    #[allow(dead_code)]
    pub fn is_complete_user_game_settings_xml(xml: &str) -> bool {
        Self::find_user_game_settings_properties_span(xml).is_some()
    }

    fn read_xml_property<'a>(xml: &'a str, tag_type: &str, prop_name: &str) -> Option<&'a str> {
        let (props_inner_start, props_close) = Self::find_user_game_settings_properties_span(xml)?;
        let props_slice = &xml[props_inner_start..props_close];
        let tag_prefix = format!("<{} name=\"{}\"", tag_type, prop_name);
        let rel_pos = props_slice.find(&tag_prefix)?;
        let after_prefix = &props_slice[rel_pos + tag_prefix.len()..];
        let trimmed = after_prefix.trim_start();
        if trimmed.starts_with("/>") {
            return Some("");
        }
        if !trimmed.starts_with('>') {
            return None;
        }
        let val_slice = &trimmed[1..];
        let close_tag = format!("</{}>", tag_type);
        let end_rel = val_slice.find(&close_tag)?;
        let val = &val_slice[..end_rel];
        if val.contains('<') {
            return None;
        }
        Some(val.trim())
    }

    /// Scoped upsert of a property strictly inside `<Item class="UserGameSettings">`'s `<Properties>` block.
    /// Handles self-closing tags (`<int name="FramerateCap"/>` or whitespace before `/>`) and returns
    /// `None` (aborting the write) if the XML is incomplete or an existing opening tag is truncated/unclosed.
    fn upsert_xml_property(
        xml: &str,
        tag_type: &str,
        prop_name: &str,
        val_str: &str,
    ) -> Option<String> {
        let (props_inner_start, props_close) = Self::find_user_game_settings_properties_span(xml)?;
        let props_slice = &xml[props_inner_start..props_close];
        let tag_prefix = format!("<{} name=\"{}\"", tag_type, prop_name);
        let open_tag = format!("<{} name=\"{}\">", tag_type, prop_name);
        let close_tag = format!("</{}>", tag_type);

        if let Some(rel_pos) = props_slice.find(&tag_prefix) {
            let tag_start = props_inner_start + rel_pos;
            let after_prefix_start = tag_start + tag_prefix.len();
            let after_prefix = &xml[after_prefix_start..props_close];
            let ws_len = after_prefix.len() - after_prefix.trim_start().len();
            let rest = &after_prefix[ws_len..];

            if rest.starts_with("/>") {
                let tag_end = after_prefix_start + ws_len + 2;
                return Some(format!(
                    "{}{}{}{}{}",
                    &xml[..tag_start],
                    open_tag,
                    val_str,
                    close_tag,
                    &xml[tag_end..]
                ));
            }
            if rest.starts_with('>') {
                let val_start = after_prefix_start + ws_len + 1;
                let end_rel = xml[val_start..props_close].find(&close_tag)?;
                // Reject truncated tag whose body spans into a following XML tag
                if xml[val_start..val_start + end_rel].contains('<') {
                    return None;
                }
                let end_idx = val_start + end_rel;
                return Some(format!("{}{}{}", &xml[..val_start], val_str, &xml[end_idx..]));
            }
            // Malformed or truncated opening tag: abort rather than injecting duplicate tags
            return None;
        }

        Some(format!(
            "{}\n\t\t\t{}{}{}{}",
            &xml[..props_inner_start],
            open_tag,
            val_str,
            close_tag,
            &xml[props_inner_start..]
        ))
    }

    /// Saves a permanent one-time `.oxidestrap.bak` copy of a real Roblox-generated settings XML
    /// (>5 properties inside `UserGameSettings`) immediately before OxideStrap's first mutation.
    fn backup_xml_once_if_real(settings_path: &Path, original_content: &str) -> std::io::Result<()> {
        let Some(file_name) = settings_path.file_name() else {
            return Ok(());
        };
        let mut bak_name = file_name.to_os_string();
        bak_name.push(".oxidestrap.bak");
        let bak_path = settings_path.with_file_name(bak_name);
        if bak_path.exists() {
            return Ok(());
        }
        if let Some((start, end)) = Self::find_user_game_settings_properties_span(original_content) {
            let prop_count = original_content[start..end].matches(" name=\"").count();
            if prop_count > 5 {
                crate::config::atomic_write_file(&bak_path, original_content)?;
            }
        }
        Ok(())
    }

    /// Resolves the safe XML `FramerateCap` integer, clamping 0 to 1 because
    /// `<int name="FramerateCap">0</int>` freezes Roblox's startup LuaApp scheduler solid white.
    fn resolve_xml_framerate_cap(target_fps: u32) -> u32 {
        if target_fps >= 2147483647 {
            crate::config::UNLIMITED_FPS
        } else {
            target_fps.max(1)
        }
    }

    /// Synchronizes an existing valid `GlobalBasicSettings_13*.xml` with native C++ `UserGameSettings`
    /// optimizations in a single locked read/compare/write pass.
    /// NEVER fabricates stub XMLs when the file is missing, NEVER overwrites truncated/invalid XML,
    /// NEVER touches `GraphicsOptimizationMode` when `profile.is_none()`, and preserves explicitly
    /// enabled MicroProfiler settings.
    pub fn apply_engine_xml_boost_profile_at(
        target_fps: u32,
        profile: Option<NetworkBoostProfile>,
        settings_path: &Path,
    ) -> std::io::Result<()> {
        // NEVER fabricate minimal stub XMLs — let Roblox/Studio initialize its full ~80-property schema natively.
        if !settings_path.is_file() {
            return Ok(());
        }

        let Some(_xml_lock) = Self::acquire_roblox_xml_lock() else {
            return Ok(());
        };

        // Re-verify existence under lock
        if !settings_path.is_file() {
            return Ok(());
        }

        let cap_val = Self::resolve_xml_framerate_cap(target_fps);
        let is_boost = matches!(
            profile,
            Some(NetworkBoostProfile::CompetitiveHitReg)
                | Some(NetworkBoostProfile::MaxResponsiveness)
                | Some(NetworkBoostProfile::SmoothAntiJitter)
        );

        let content = fs::read_to_string(settings_path)?;
        if !Self::is_complete_user_game_settings_xml(&content) {
            return Ok(());
        }

        let Some(mut updated) =
            Self::upsert_xml_property(&content, "int", "FramerateCap", &cap_val.to_string())
        else {
            return Ok(());
        };

        if is_boost {
            // Keep GraphicsOptimizationMode=1 under active boost so Roblox's Graphics Quality slider stays at native fidelity
            let Some(next) = Self::upsert_xml_property(&updated, "token", "GraphicsOptimizationMode", "1") else {
                return Ok(());
            };
            updated = next;

            // Preserve explicitly user-enabled MicroProfiler settings rather than clobbering them
            let micro_web_enabled = Self::read_xml_property(&content, "bool", "MicroProfilerWebServerEnabled")
                .map_or(false, |v| v.eq_ignore_ascii_case("true"));
            if !micro_web_enabled {
                let Some(next) = Self::upsert_xml_property(
                    &updated,
                    "bool",
                    "MicroProfilerWebServerEnabled",
                    "false",
                ) else {
                    return Ok(());
                };
                updated = next;
            }

            let onscreen_prof_enabled = Self::read_xml_property(&content, "bool", "OnScreenProfilerEnabled")
                .map_or(false, |v| v.eq_ignore_ascii_case("true"));
            if !onscreen_prof_enabled {
                let Some(next) = Self::upsert_xml_property(
                    &updated,
                    "bool",
                    "OnScreenProfilerEnabled",
                    "false",
                ) else {
                    return Ok(());
                };
                updated = next;
            }
        }

        if updated != content {
            Self::backup_xml_once_if_real(settings_path, &content)?;
            crate::config::atomic_write_file(settings_path, &updated)?;
        }
        Ok(())
    }

    /// Synchronizes an existing valid `GlobalBasicSettings_13*.xml` path atomically so tests or custom
    /// paths can be targeted. NEVER fabricates stub XMLs when the file is missing or overwrites truncated XML.
    pub fn update_global_basic_settings_at(target_fps: u32, settings_path: &Path) -> std::io::Result<()> {
        if !settings_path.is_file() {
            return Ok(());
        }

        let Some(_xml_lock) = Self::acquire_roblox_xml_lock() else {
            return Ok(());
        };

        if !settings_path.is_file() {
            return Ok(());
        }

        let cap_val = Self::resolve_xml_framerate_cap(target_fps);
        let content = fs::read_to_string(settings_path)?;
        if !Self::is_complete_user_game_settings_xml(&content) {
            return Ok(());
        }

        let Some(new_content) =
            Self::upsert_xml_property(&content, "int", "FramerateCap", &cap_val.to_string())
        else {
            return Ok(());
        };

        if new_content != content {
            Self::backup_xml_once_if_real(settings_path, &content)?;
            crate::config::atomic_write_file(settings_path, &new_content)?;
        }
        Ok(())
    }

    fn managed_custom_flag_keys_for_config(config: &AppConfig) -> Vec<String> {
        let mut keys: Vec<String> = Vec::new();
        let boost_profile = config
            .active_network_boost
            .as_deref()
            .and_then(NetworkBoostProfile::from_config_key);
        let has_active_boost = boost_profile.is_some();

        for key in config.custom_flags.keys() {
            if Self::is_fake_community_flag(key) {
                continue;
            }
            if has_active_boost && Self::is_booster_managed_flag(key) {
                continue;
            }
            keys.push(key.clone());
        }

        if let Some(profile) = boost_profile {
            let mut boost_map = serde_json::Map::new();
            Self::insert_profile_engine_flags(profile, &mut boost_map);
            for key in boost_map.keys() {
                keys.push(key.clone());
            }
        }

        keys.sort();
        keys.dedup();
        keys
    }

    /// Reads `state.json` directly while the caller already holds `ConfigFileLock`
    /// (deadlock-free regardless of whether `AppState::load_raw` acquires `ConfigFileLock`).
    fn read_state_file_unlocked() -> AppState {
        let state_path = Paths::state_file();
        if let Ok(content) = fs::read_to_string(&state_path) {
            if !content.trim().is_empty() {
                if let Ok(state) = serde_json::from_str::<AppState>(&content) {
                    return state;
                }
            }
        }
        let backup_path = state_path.with_extension("json.bak");
        if let Ok(content) = fs::read_to_string(&backup_path) {
            if !content.trim().is_empty() {
                if let Ok(state) = serde_json::from_str::<AppState>(&content) {
                    return state;
                }
            }
        }
        AppState::default()
    }

    fn write_state_file_unlocked(state: &AppState) {
        let state_path = Paths::state_file();
        if let Some(parent) = state_path.parent() {
            if !crate::launcher::gpu_driver::is_test_harness_active()
                || parent.exists()
                || !state.managed_custom_flag_keys.is_empty()
            {
                let _ = fs::create_dir_all(parent);
                if let Ok(json) = serde_json::to_string_pretty(state) {
                    let _ = crate::config::atomic_write_file(&state_path, &json);
                }
            }
        }
    }

    fn sync_managed_custom_flag_keys_with_desired(desired: Vec<String>) {
        let _lock = crate::config::ConfigFileLock::acquire();
        let mut state = Self::read_state_file_unlocked();
        if state.managed_custom_flag_keys != desired {
            state.managed_custom_flag_keys = desired;
            Self::write_state_file_unlocked(&state);
        }
    }

    fn sync_managed_custom_flag_keys(config: &AppConfig) {
        let desired = Self::managed_custom_flag_keys_for_config(config);
        Self::sync_managed_custom_flag_keys_with_desired(desired);
    }

    fn mirror_live_flags_to_secondary_targets(
        flags: &serde_json::Map<String, Value>,
        serialized: &str,
        target_file: Option<&Path>,
        config: &AppConfig,
        only_if_existing: bool,
    ) {
        let roblox_root = Paths::roblox_client_settings_file();
        if target_file != Some(roblox_root.as_path())
            && config.studio_custom_flags.is_empty()
            && !Paths::studio_flags_file().exists()
            && (!only_if_existing || roblox_root.is_file())
        {
            let mut root_safe = flags.clone();
            Self::sanitize_studio_flags_map(&mut root_safe);
            let root_serialized = Self::format_flags_map_categorized(&root_safe);
            let rbx_needs = match fs::read_to_string(&roblox_root) {
                Ok(existing) => existing != root_serialized,
                Err(_) => !only_if_existing,
            };
            if rbx_needs {
                let _ = crate::config::atomic_write_file(&roblox_root, &root_serialized);
            }
        }

        let bloxstrap_mod = Paths::bloxstrap_modifications_client_settings_file();
        if target_file != Some(bloxstrap_mod.as_path())
            && Paths::bloxstrap_dir().exists()
            && (!only_if_existing || bloxstrap_mod.is_file())
        {
            let blox_needs = match fs::read_to_string(&bloxstrap_mod) {
                Ok(existing) => existing != serialized,
                Err(_) => !only_if_existing,
            };
            if blox_needs {
                let _ = crate::config::atomic_write_file(&bloxstrap_mod, serialized);
            }
        }

        let oxidestrap_mod = Paths::oxidestrap_mods_client_settings_file();
        if target_file != Some(oxidestrap_mod.as_path())
            && (!only_if_existing || oxidestrap_mod.is_file())
        {
            let ox_needs = match fs::read_to_string(&oxidestrap_mod) {
                Ok(existing) => existing != serialized,
                Err(_) => !only_if_existing,
            };
            if ox_needs {
                let _ = crate::config::atomic_write_file(&oxidestrap_mod, serialized);
            }
        }
    }

    fn apply_to_version_internal(
        version_dir: &Path,
        config: &AppConfig,
        preserve_unmanaged_disk_flags: bool,
        preloaded_state: Option<&AppState>,
        defer_secondary_mirrors: bool,
    ) -> std::io::Result<()> {
        // Auto-restore any leftover Safe Mode backup before applying normal flags
        let _ = Self::restore_version_flags_from_safe_mode(version_dir, false);

        let settings_dir = version_dir.join("ClientSettings");
        let target_file = settings_dir.join("ClientAppSettings.json");

        let existing_target = fs::read_to_string(&target_file).ok();
        let mut flags: serde_json::Map<String, Value> = if preserve_unmanaged_disk_flags {
            existing_target
                .as_deref()
                .and_then(Self::parse_existing_flags_json)
                .unwrap_or_default()
        } else {
            serde_json::Map::new()
        };

        let desired_managed_keys = Self::managed_custom_flag_keys_for_config(config);

        // Hold ConfigFileLock across the entire managed_custom_flag_keys load + update transaction
        // whenever preloaded_state is None so concurrent writers cannot drop managed key updates.
        let _managed_tx_lock = if preloaded_state.is_none() {
            Some(crate::config::ConfigFileLock::acquire())
        } else {
            None
        };
        let mut locked_disk_state: Option<AppState> = if _managed_tx_lock.is_some() {
            Some(Self::read_state_file_unlocked())
        } else {
            None
        };

        let managed_keys_unchanged = if let Some(st) = preloaded_state {
            st.managed_custom_flag_keys == desired_managed_keys
        } else if let Some(ref st) = locked_disk_state {
            st.managed_custom_flag_keys == desired_managed_keys
        } else {
            false
        };

        if preserve_unmanaged_disk_flags {
            // 1. Purge all preset keys unconditionally (case-insensitively) so obsolete choices do not linger
            Self::remove_keys_ci(
                &mut flags,
                &[
                    "FFlagTaskSchedulerLimitTargetFpsTo240",
                    "FFlagTaskSchedulerLimitTargetFpsTo2402",
                    "FFlagEnableRefreshRateGuard",
                    "FFlagDebugGraphicsPreferVulkan",
                    "FFlagDebugGraphicsPreferD3D11",
                    "FFlagDebugGraphicsPreferD3D11FL10",
                    "FFlagDebugGraphicsPreferD3D12",
                    "FFlagDebugGraphicsDisableVulkan",
                    "FFlagDebugGraphicsDisableDirect3D11",
                    "FFlagDebugForceFutureIsBrightPhase3",
                    "DFFlagDebugRenderForceTechnologyVoxel",
                    "DFFlagTextureQualityOverrideEnabled",
                    "DFIntTextureQualityOverride",
                    "FIntAntialiasingQuality",
                    "FFlagDisablePostFx",
                    "FIntFRMMaxGrassDistance",
                    "FIntFRMMinGrassDistance",
                    "FFlagEnableInGameMenuChrome",
                    "FFlagDisableNewIGMinDUA",
                    "FFlagEnableBubbleChatFromChatService",
                    "FFlagDisableFaceAnim",
                    "DFFlagEnableDynamicHeadByDefault",
                    "DFIntAnimationLodFacsDistanceMin",
                    "DFIntAnimationLodFacsDistanceMax",
                    "DFIntAnimationLodFacsVisibilityDenominator",
                    "DFIntS2PhysicsSenderRate",
                    "DFIntMaxAcceptableUpdateDelay",
                    "DFIntClientPacketMaxDelayMs",
                    "DFIntLargePacketQueueSizeCutoffMB",
                    "DFIntNetworkPredictPhysFactor",
                    "DFIntRakNetMaxSplitPackets",
                ],
            );
            // Always purge stale BOOST_MANAGED_KEYS not explicitly in config.custom_flags,
            // even when config.active_network_boost is None (Vanilla reset across versions).
            if config.active_network_boost.is_some() {
                flags.retain(|k, _| !Self::is_booster_managed_flag(k));
            } else {
                flags.retain(|k, _| {
                    !Self::is_booster_managed_flag(k)
                        || config.custom_flags.keys().any(|ck| ck.eq_ignore_ascii_case(k))
                });
            }
            // Purge custom/profile keys previously written by OxideStrap (case-insensitively)
            let prev_managed_keys: &[String] = if let Some(st) = preloaded_state {
                &st.managed_custom_flag_keys
            } else if let Some(ref st) = locked_disk_state {
                &st.managed_custom_flag_keys
            } else {
                &[]
            };
            if !prev_managed_keys.is_empty() {
                flags.retain(|k, _| !prev_managed_keys.iter().any(|prev| k.eq_ignore_ascii_case(prev)));
            }
            Self::scrub_fake_community_flags(&mut flags);
        }

        // 2. Apply all configured presets and custom flags from config
        let generated = Self::generate_flags(config);
        for (k, v) in generated {
            flags.insert(k, v);
        }

        Self::sanitize_flags_map(&mut flags);

        let serialized = Self::format_flags_map_categorized(&flags);

        // Sub-millisecond fast check using the already-loaded content to avoid redundant disk reads/writes
        let needs_write = existing_target.as_deref() != Some(serialized.as_str());

        if needs_write {
            fs::create_dir_all(&settings_dir)?;
            crate::config::atomic_write_file(&target_file, &serialized)?;
        }

        if !managed_keys_unchanged {
            if let Some(ref mut st) = locked_disk_state {
                st.managed_custom_flag_keys = desired_managed_keys;
                Self::write_state_file_unlocked(st);
                drop(_managed_tx_lock);
            } else {
                drop(_managed_tx_lock);
                Self::sync_managed_custom_flag_keys_with_desired(desired_managed_keys);
            }
        } else {
            drop(_managed_tx_lock);
        }

        // Mirror to other locations atomically if they exist or differ (only when targeting a live Roblox version installation).
        // On hot unchanged launches (`defer_secondary_mirrors && !needs_write`), skip reading/cloning/formatting the 3 mirrors.
        let is_live_roblox = version_dir.starts_with(Paths::roblox_versions_dir())
            || version_dir.starts_with(Paths::bloxstrap_versions_dir());

        if is_live_roblox && !(defer_secondary_mirrors && !needs_write) {
            Self::mirror_live_flags_to_secondary_targets(
                &flags,
                &serialized,
                Some(&target_file),
                config,
                false,
            );
        }

        Ok(())
    }

    /// Applies flags to a specific Roblox version using an optional caller-preloaded `AppState`
    /// (avoiding `ConfigFileLock` + re-parsing `state.json`) and optional deferral of secondary
    /// mirror file syncs on unchanged hot launches (`defer_secondary_mirrors && !needs_write`).
    #[allow(dead_code)]
    pub fn apply_to_version_with_state(
        version_dir: &Path,
        config: &AppConfig,
        preloaded_state: Option<&AppState>,
        defer_secondary_mirrors: bool,
    ) -> std::io::Result<()> {
        Self::apply_to_version_internal(
            version_dir,
            config,
            true,
            preloaded_state,
            defer_secondary_mirrors,
        )
    }

    /// Applies flags to a specific Roblox version without wiping unmanaged external disk flags,
    /// while removing any previously OxideStrap-managed custom/profile keys that are no longer active.
    pub fn apply_to_version(version_dir: &Path, config: &AppConfig) -> std::io::Result<()> {
        Self::apply_to_version_with_state(version_dir, config, None, false)
    }

    /// Authoritatively replaces a version directory's `ClientAppSettings.json` (and live mirrors)
    /// to match `config` cleanly on profile switch, preset apply, or backup restore.
    pub fn apply_profile_to_version(version_dir: &Path, config: &AppConfig) -> std::io::Result<()> {
        Self::apply_to_version_internal(version_dir, config, false, None, false)
    }

    /// Authoritatively updates any existing secondary `ClientAppSettings.json` mirror locations
    /// from `config` when no local Player version directory is resolved.
    pub fn sync_authoritative_mirrors_only(config: &AppConfig) -> std::io::Result<()> {
        let mut flags: serde_json::Map<String, Value> = Self::generate_flags(config)
            .into_iter()
            .collect();
        Self::sanitize_flags_map(&mut flags);
        let serialized = Self::format_flags_map_categorized(&flags);
        Self::sync_managed_custom_flag_keys(config);
        Self::mirror_live_flags_to_secondary_targets(&flags, &serialized, None, config, true);
        Ok(())
    }

    /// Synchronizes the resolved Player `ClientAppSettings.json` (and authoritative mirrors)
    /// to match `config` on profile switch or idle auto-profile recovery.
    pub fn apply_profile_to_installed_player(config: &AppConfig) {
        if let Some((_, ref ver_dir)) =
            crate::launcher::updater::RobloxUpdater::resolve_player_version_for_launch(config)
        {
            let _ = Self::apply_profile_to_version(ver_dir, config);
            let is_live_roblox = ver_dir.starts_with(Paths::roblox_versions_dir())
                || ver_dir.starts_with(Paths::bloxstrap_versions_dir());
            if !is_live_roblox {
                let _ = Self::sync_authoritative_mirrors_only(config);
            }
        } else {
            let _ = Self::sync_authoritative_mirrors_only(config);
        }
    }

    fn safe_mode_backup_path_for(target_file: &Path) -> PathBuf {
        target_file.with_file_name("ClientAppSettings.json.safemode.bak")
    }

    fn park_settings_file_for_safe_mode(target_file: &Path) -> std::io::Result<()> {
        if !target_file.is_file() {
            return Ok(());
        }
        let bak_file = Self::safe_mode_backup_path_for(target_file);
        if !bak_file.exists() {
            fs::rename(target_file, &bak_file)?;
        } else {
            // Nested Safe Mode call: preserve the original `.safemode.bak` without overwriting it
            fs::remove_file(target_file)?;
        }
        Ok(())
    }

    fn restore_settings_file_from_safe_mode(target_file: &Path) -> std::io::Result<()> {
        let bak_file = Self::safe_mode_backup_path_for(target_file);
        if bak_file.is_file() {
            if !target_file.exists() {
                fs::rename(&bak_file, target_file)?;
            } else {
                // Target was already re-created by a fresh save/apply; clean up stale backup
                let _ = fs::remove_file(&bak_file);
            }
        }
        Ok(())
    }

    /// Parks FastFlag overrides from a Roblox version directory into `ClientAppSettings.json.safemode.bak`
    /// for Safe Mode without permanently deleting user flags or mutating `config.json`, `studio_flags.json`, or `mods/`.
    /// - For Studio Safe Mode, also parks `%LocalAppData%\Roblox\ClientSettings\ClientAppSettings.json`
    ///   when no Roblox Player instance is running (Studio 0.745+ reads root `ClientSettings`).
    /// - For Player Safe Mode on live installations, skips parking shared/live files if another
    ///   `RobloxPlayerBeta.exe` instance is already running.
    pub fn clear_version_flags_for_safe_mode(
        version_dir: &Path,
        is_studio: bool,
        config: &AppConfig,
    ) -> std::io::Result<()> {
        let settings_dir = version_dir.join("ClientSettings");
        let target_file = settings_dir.join("ClientAppSettings.json");
        let is_live_roblox = version_dir.starts_with(Paths::roblox_versions_dir())
            || version_dir.starts_with(Paths::bloxstrap_versions_dir());
        let is_live_studio = is_studio && (version_dir == Paths::roblox_studio_dir() || is_live_roblox);

        if !is_studio && is_live_roblox && crate::launcher::process::is_roblox_running() {
            return Ok(());
        }

        Self::park_settings_file_for_safe_mode(&target_file)?;

        if is_studio {
            if is_live_studio && !crate::launcher::process::is_roblox_running() {
                let roblox_root = Paths::roblox_client_settings_file();
                let _ = Self::park_settings_file_for_safe_mode(&roblox_root);
            }
        } else if is_live_roblox
            && config.studio_custom_flags.is_empty()
            && !Paths::studio_flags_file().exists()
            && !crate::launcher::process::is_roblox_studio_running()
            && !crate::launcher::process::is_roblox_running()
        {
            let roblox_root = Paths::roblox_client_settings_file();
            let _ = Self::park_settings_file_for_safe_mode(&roblox_root);
        }

        Ok(())
    }

    /// Restores any `ClientAppSettings.json.safemode.bak` parked by `clear_version_flags_for_safe_mode`
    /// on Safe Mode exit or before the next normal launch.
    #[allow(dead_code)]
    pub fn restore_version_flags_from_safe_mode(
        version_dir: &Path,
        is_studio: bool,
    ) -> std::io::Result<()> {
        let target_file = version_dir
            .join("ClientSettings")
            .join("ClientAppSettings.json");
        Self::restore_settings_file_from_safe_mode(&target_file)?;

        let is_live_roblox = version_dir.starts_with(Paths::roblox_versions_dir())
            || version_dir.starts_with(Paths::bloxstrap_versions_dir());
        let is_live_studio = is_studio && (version_dir == Paths::roblox_studio_dir() || is_live_roblox);
        if is_live_roblox || is_live_studio {
            let roblox_root = Paths::roblox_client_settings_file();
            let _ = Self::restore_settings_file_from_safe_mode(&roblox_root);
        }

        Ok(())
    }

    /// Applies flags to installed Roblox Studio installations if present
    pub fn sync_to_installed_studio(config: &AppConfig) {
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return;
        }
        for studio_dir in crate::launcher::updater::RobloxUpdater::get_all_installed_studio_dirs() {
            let _ = Self::apply_to_studio_version(&studio_dir, config);
        }
    }

    /// Injects FastFlags directly into Roblox Studio's `<StudioDir>\ClientSettings\ClientAppSettings.json`.
    /// Uses Studio's independent FastFlag profile (`studio_custom_flags` authoritative when non-empty,
    /// otherwise `studio_flags.json`), sanitizes flags, filters Studio-incompatible keys when falling
    /// back to Player flags, and ensures Studio's ClientSettings directory exists.
    #[allow(dead_code)]
    pub fn apply_to_studio_version(studio_dir: &Path, config: &AppConfig) -> std::io::Result<PathBuf> {
        // Auto-restore any leftover Safe Mode backup before applying normal Studio flags
        let _ = Self::restore_version_flags_from_safe_mode(studio_dir, true);

        let settings_dir = studio_dir.join("ClientSettings");
        let target_file = settings_dir.join("ClientAppSettings.json");

        let studio_profile_file = Paths::studio_flags_file();
        let is_live_studio = studio_dir == Paths::roblox_studio_dir()
            || studio_dir.starts_with(Paths::roblox_versions_dir())
            || studio_dir.starts_with(Paths::bloxstrap_versions_dir());

        let existing_target = fs::read_to_string(&target_file).ok();
        let mut flags: serde_json::Map<String, Value> = if !config.studio_custom_flags.is_empty() {
            // Authoritative Studio profile in config: never resurrect deleted keys from stale studio_flags.json
            Self::generate_studio_flags(config).into_iter().collect()
        } else if is_live_studio && studio_profile_file.exists() {
            fs::read_to_string(&studio_profile_file)
                .ok()
                .and_then(|c| Self::parse_existing_flags_json(&c))
                .unwrap_or_else(|| Self::generate_studio_flags(config).into_iter().collect())
        } else {
            let mut m: serde_json::Map<String, Value> = existing_target
                .as_deref()
                .and_then(Self::parse_existing_flags_json)
                .unwrap_or_default();

            // Purge preset keys case-insensitively (including D3D12) before applying fallback config
            Self::remove_keys_ci(
                &mut m,
                &[
                    "FFlagTaskSchedulerLimitTargetFpsTo240",
                    "FFlagTaskSchedulerLimitTargetFpsTo2402",
                    "FFlagEnableRefreshRateGuard",
                    "FFlagDebugGraphicsPreferVulkan",
                    "FFlagDebugGraphicsPreferD3D11",
                    "FFlagDebugGraphicsPreferD3D11FL10",
                    "FFlagDebugGraphicsPreferD3D12",
                    "FFlagDebugGraphicsDisableVulkan",
                    "FFlagDebugGraphicsDisableDirect3D11",
                    "FFlagDebugForceFutureIsBrightPhase3",
                    "DFFlagDebugRenderForceTechnologyVoxel",
                    "DFFlagTextureQualityOverrideEnabled",
                    "DFIntTextureQualityOverride",
                    "FIntAntialiasingQuality",
                    "FFlagDisablePostFx",
                    "FIntFRMMaxGrassDistance",
                    "FIntFRMMinGrassDistance",
                    "FFlagEnableInGameMenuChrome",
                    "FFlagDisableNewIGMinDUA",
                    "FFlagEnableBubbleChatFromChatService",
                    "FFlagDisableFaceAnim",
                    "DFFlagEnableDynamicHeadByDefault",
                    "DFIntAnimationLodFacsDistanceMin",
                    "DFIntAnimationLodFacsDistanceMax",
                    "DFIntAnimationLodFacsVisibilityDenominator",
                    "DFIntS2PhysicsSenderRate",
                    "DFIntMaxAcceptableUpdateDelay",
                    "DFIntClientPacketMaxDelayMs",
                    "DFIntLargePacketQueueSizeCutoffMB",
                    "DFIntNetworkPredictPhysFactor",
                    "DFIntRakNetMaxSplitPackets",
                ],
            );
            Self::scrub_fake_community_flags(&mut m);

            for (k, v) in Self::generate_flags(config) {
                if Self::studio_incompatible_reason(&k).is_some() {
                    continue;
                }
                m.insert(k, v);
            }
            m
        };

        Self::sanitize_studio_flags_map(&mut flags);

        let serialized = Self::format_flags_map_categorized(&flags);

        let needs_write = existing_target.as_deref() != Some(serialized.as_str());

        if needs_write {
            fs::create_dir_all(&settings_dir)?;
            crate::config::atomic_write_file(&target_file, &serialized)?;
        }

        Ok(target_file)
    }

    /// Sanitizes FastFlag value types (Bool/Int/String, rejecting floats in Int flags) and negative
    /// FPS values without rewriting renderer conflicts or injecting extra keys — suitable for raw
    /// editor saves (`save_from_json`) so Crash Doctor can still surface conflicting renderer flags.
    fn sanitize_flag_types_and_fps(flags: &mut serde_json::Map<String, Value>) {
        Self::sanitize_flags_map_inner(flags, false);
    }

    /// Sanitizes FastFlags to prevent crashes, type mismatches, or anti-cheat triggers:
    /// - Case-insensitive prefix normalization for `FFlag`/`DFFlag`/`SFFlag`, `FInt`/`DFInt`/`SFInt`,
    ///   and `FString`/`DFString`/`SFString`
    /// - Rejects non-integer floats in `FInt`/`DFInt`/`SFInt` so `-5.5` cannot bypass FPS sanitization
    /// - Removes deprecated/unsupported `FFlagDebugGraphicsPreferOpenGL` and `FFlagDebugGraphicsPreferMetal`
    pub fn sanitize_flags_map(flags: &mut serde_json::Map<String, Value>) {
        Self::sanitize_flags_map_inner(flags, true);
    }

    fn sanitize_flags_map_inner(flags: &mut serde_json::Map<String, Value>, resolve_backends: bool) {
        let starts_ci = |s: &str, prefix: &str| {
            crate::launcher::cpu_features::starts_with_ignore_ascii_case(s, prefix)
        };
        let is_truthy = |v: &Value| -> bool {
            v.as_bool() == Some(true)
                || v.as_i64() == Some(1)
                || v.as_u64() == Some(1)
                || v.as_str()
                    .map_or(false, |s| s.eq_ignore_ascii_case("true") || s.trim() == "1")
        };

        let mut to_remove = Vec::new();
        let mut to_insert = Vec::new();

        for (k, v) in flags.iter() {
            if starts_ci(k, "FFlag") || starts_ci(k, "DFFlag") || starts_ci(k, "SFFlag") {
                match v {
                    Value::Bool(_) => {}
                    Value::String(s) => {
                        let lower = s.trim().to_ascii_lowercase();
                        if lower == "true" || lower == "1" {
                            to_insert.push((k.clone(), json!("True")));
                        } else if lower == "false" || lower == "0" {
                            to_insert.push((k.clone(), json!("False")));
                        } else {
                            // Invalid boolean string value (e.g. "Active")
                            to_remove.push(k.clone());
                        }
                    }
                    Value::Number(n) => {
                        if n.as_i64() == Some(1) || n.as_u64() == Some(1) {
                            to_insert.push((k.clone(), json!("True")));
                        } else if n.as_i64() == Some(0) || n.as_u64() == Some(0) {
                            to_insert.push((k.clone(), json!("False")));
                        } else {
                            to_remove.push(k.clone());
                        }
                    }
                    _ => {
                        to_remove.push(k.clone());
                    }
                }
            } else if starts_ci(k, "DFInt") || starts_ci(k, "FInt") || starts_ci(k, "SFInt") {
                match v {
                    Value::Number(n) => {
                        // Reject non-integer floats (e.g. -5.5) so they cannot bypass FPS/integer validation
                        if n.as_i64().is_none() && n.as_u64().is_none() {
                            to_remove.push(k.clone());
                        }
                    }
                    Value::String(s) => {
                        if let Ok(num) = s.trim().parse::<i64>() {
                            to_insert.push((k.clone(), json!(num)));
                        } else {
                            to_remove.push(k.clone());
                        }
                    }
                    _ => {
                        to_remove.push(k.clone());
                    }
                }
            } else if starts_ci(k, "FString") || starts_ci(k, "DFString") || starts_ci(k, "SFString") {
                match v {
                    Value::String(_) => {}
                    Value::Bool(b) => {
                        to_insert.push((k.clone(), Value::String(if *b { "True" } else { "False" }.to_string())));
                    }
                    Value::Number(n) => {
                        to_insert.push((k.clone(), Value::String(n.to_string())));
                    }
                    _ => {
                        to_remove.push(k.clone());
                    }
                }
            }
        }

        for k in to_remove {
            flags.remove(&k);
        }
        for (k, v) in to_insert {
            flags.insert(k, v);
        }

        // 3. Rendering Backend Persistence & Safety (case-insensitive):
        if resolve_backends {
            // Vulkan preference is preserved when requested. Ensure DisableVulkan is False when Vulkan is preferred.
            let is_vulkan_requested = flags
                .iter()
                .any(|(k, v)| k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferVulkan") && is_truthy(v));
            if is_vulkan_requested {
                Self::remove_keys_ci(
                    flags,
                    &[
                        "FFlagDebugGraphicsPreferVulkan",
                        "FFlagDebugGraphicsDisableVulkan",
                        "FFlagDebugGraphicsPreferD3D11",
                        "FFlagDebugGraphicsPreferD3D11FL10",
                        "FFlagDebugGraphicsPreferD3D12",
                    ],
                );
                flags.insert("FFlagDebugGraphicsPreferVulkan".to_string(), json!("True"));
                flags.insert("FFlagDebugGraphicsDisableVulkan".to_string(), json!("False"));
            }

            // Remove removed/unsupported OpenGL & Metal backend flags case-insensitively
            Self::remove_keys_ci(
                flags,
                &[
                    "FFlagDebugGraphicsPreferOpenGL",
                    "FFlagDebugGraphicsPreferMetal",
                ],
            );
        }

        // 4. Framerate Limiter Sanity (case-insensitive):
        // Zero (0) is strictly preserved as a valid user-specified target framerate.
        // Uncapped framerates are 9999 or greater. Overflow values (>= 2147483647) normalize to UNLIMITED_FPS (9999).
        // Negative target framerates trigger divisions by zero or infinite hangs in the task scheduler and reset to 240.
        if let Some(target_fps_val) = Self::get_flag_ci(flags, "DFIntTaskSchedulerTargetFps").cloned() {
            let num_opt = match &target_fps_val {
                Value::Number(n) => n.as_i64().or_else(|| {
                    n.as_u64().map(|u| {
                        if u >= 2147483647 {
                            crate::config::UNLIMITED_FPS as i64
                        } else {
                            u as i64
                        }
                    })
                }),
                Value::String(s) => s.trim().parse::<i64>().ok().or_else(|| {
                    s.trim().parse::<u64>().ok().map(|u| {
                        if u >= 2147483647 {
                            crate::config::UNLIMITED_FPS as i64
                        } else {
                            u as i64
                        }
                    })
                }),
                _ => None,
            };
            Self::remove_keys_ci(flags, &["DFIntTaskSchedulerTargetFps"]);
            if let Some(num) = num_opt {
                if num >= 2147483647 {
                    flags.insert(
                        "DFIntTaskSchedulerTargetFps".to_string(),
                        json!(crate::config::UNLIMITED_FPS),
                    );
                } else if num < 0 {
                    flags.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(240));
                } else {
                    flags.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(num));
                }
            }
        }
    }

    /// Evaluates edited FastFlags against Hyperion/Roblox Player allowlist heuristics so users see
    /// which keys remain locally effective vs. likely ignored by Roblox Player clients.
    pub fn audit_flags_allowlist(raw_json: &str, is_studio: bool) -> AllowlistAuditReport {
        use crate::fastflags::catalog::{AllowlistStatus, FlagCatalog};
        let cleaned = Self::strip_json_comments(raw_json);
        let parsed: serde_json::Map<String, Value> = match serde_json::from_str(&cleaned) {
            Ok(m) => m,
            Err(_) => return AllowlistAuditReport::default(),
        };
        let mut report = AllowlistAuditReport {
            total_flags: parsed.len(),
            ..Default::default()
        };
        if is_studio {
            report.honored_local = parsed.len();
            return report;
        }
        for key in parsed.keys() {
            match FlagCatalog::classify_allowlist_status(key) {
                AllowlistStatus::EngineXmlBacked => report.xml_or_gpu_backed += 1,
                AllowlistStatus::HonoredLocal => report.honored_local += 1,
                AllowlistStatus::MayBeDroppedByAllowlist => report.may_be_dropped.push(key.clone()),
                AllowlistStatus::UnknownCustom => report.unknown_custom.push(key.clone()),
            }
        }
        report
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AllowlistAuditReport {
    pub total_flags: usize,
    pub xml_or_gpu_backed: usize,
    pub honored_local: usize,
    pub may_be_dropped: Vec<String>,
    pub unknown_custom: Vec<String>,
}

/// Bounded multi-step undo/redo history for FastFlags JSON text.
#[derive(Debug, Clone)]
pub struct FastFlagUndoHistory {
    entries: Vec<String>,
    cursor: usize,
    max_entries: usize,
}

impl FastFlagUndoHistory {
    pub const DEFAULT_MAX_ENTRIES: usize = 100;

    pub fn new(initial: String) -> Self {
        Self::with_capacity(initial, Self::DEFAULT_MAX_ENTRIES)
    }

    pub fn with_capacity(initial: String, max_entries: usize) -> Self {
        Self {
            entries: vec![initial],
            cursor: 0,
            max_entries: max_entries.max(2),
        }
    }

    pub fn current(&self) -> &str {
        self.entries.get(self.cursor).map(|s| s.as_str()).unwrap_or("")
    }

    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[allow(dead_code)]
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn can_undo(&self) -> bool {
        self.cursor > 0
    }

    pub fn can_redo(&self) -> bool {
        self.cursor + 1 < self.entries.len()
    }

    /// Ensures the current active snapshot matches `current_text` before applying a mutation.
    pub fn ensure_baseline(&mut self, current_text: &str) {
        if self.current() != current_text {
            self.record(current_text);
        }
    }

    /// Records a new snapshot, deduplicating consecutive identical entries and discarding any redo tail.
    pub fn record(&mut self, next_text: &str) -> bool {
        if self.entries.get(self.cursor).map(|s| s.as_str()) == Some(next_text) {
            return false;
        }
        self.entries.truncate(self.cursor + 1);
        self.entries.push(next_text.to_string());
        while self.entries.len() > self.max_entries {
            self.entries.remove(0);
        }
        self.cursor = self.entries.len().saturating_sub(1);
        true
    }

    pub fn undo(&mut self) -> Option<&str> {
        if !self.can_undo() {
            return None;
        }
        self.cursor -= 1;
        Some(self.entries[self.cursor].as_str())
    }

    pub fn redo(&mut self) -> Option<&str> {
        if !self.can_redo() {
            return None;
        }
        self.cursor += 1;
        Some(self.entries[self.cursor].as_str())
    }

    pub fn reset(&mut self, initial: String) {
        self.entries.clear();
        self.entries.push(initial);
        self.cursor = 0;
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FastFlagDiffChange {
    pub key: String,
    pub old_value: Value,
    pub new_value: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FastFlagImportDiff {
    pub added: Vec<(String, Value)>,
    pub modified: Vec<FastFlagDiffChange>,
    pub removed: Vec<(String, Value)>,
    pub unchanged_count: usize,
    pub merged_json: String,
    pub imported_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlagSyncDiffStatus {
    Same,
    OnlyInPlayer,
    OnlyInStudio,
    Different,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FlagSyncDiffEntry {
    pub key: String,
    pub status: FlagSyncDiffStatus,
    pub player_value: Option<Value>,
    pub studio_value: Option<Value>,
    pub incompatible_for_studio: Option<&'static str>,
    pub incompatible_for_player: Option<&'static str>,
}

impl FlagSyncDiffEntry {
    pub fn can_copy_to_studio(&self) -> bool {
        self.player_value.is_some()
            && self.incompatible_for_studio.is_none()
            && self.status != FlagSyncDiffStatus::Same
    }

    pub fn can_copy_to_player(&self) -> bool {
        self.studio_value.is_some()
            && self.incompatible_for_player.is_none()
            && self.status != FlagSyncDiffStatus::Same
    }

    pub fn is_incompatible(&self) -> bool {
        self.incompatible_for_studio.is_some() || self.incompatible_for_player.is_some()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FlagSyncDiffReport {
    pub entries: Vec<FlagSyncDiffEntry>,
    pub same_count: usize,
    pub only_player_count: usize,
    pub only_studio_count: usize,
    pub different_count: usize,
    pub excluded_for_studio_count: usize,
    pub excluded_for_player_count: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FlagSyncCopyResult {
    pub copied_keys: Vec<String>,
    pub skipped_incompatible: Vec<(String, &'static str)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_flag_generation_fps() {
        let mut config = AppConfig::default();
        config.target_fps = 165;
        let flags = FastFlagManager::generate_flags(&config);

        assert_eq!(flags.get("DFIntTaskSchedulerTargetFps"), Some(&json!(165)));
    }

    #[test]
    fn test_flag_generation_vulkan() {
        let mut config = AppConfig::default();
        config.rendering_api = RenderingApi::Vulkan;
        let flags = FastFlagManager::generate_flags(&config);

        assert_eq!(
            flags.get("FFlagDebugGraphicsPreferVulkan"),
            Some(&json!("True"))
        );
    }

    #[test]
    fn test_format_json() {
        let unformatted = r#"{"FFlagDebugDisplayFPS":"True","DFIntTaskSchedulerTargetFps":144}"#;
        let formatted = FastFlagManager::format_json(unformatted).expect("Formatting should succeed");
        assert!(formatted.contains('\n'));
        assert!(formatted.contains("\"FFlagDebugDisplayFPS\": \"True\""));
    }

    #[test]
    fn test_save_from_json_sync_and_validation() {
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                crate::config::Paths::set_test_config_path(None);
                crate::config::Paths::set_test_oxidestrap_dir(None);
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_test_version_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);
        let _guard = Guard(temp_dir.clone());
        let test_cfg = temp_dir.join("config.json");
        crate::config::Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));
        crate::config::Paths::set_test_config_path(Some(test_cfg));
        let mut config = AppConfig::default();

        let json_input = r#"{
            "DFIntTaskSchedulerTargetFps": 360,
            "FFlagDebugGraphicsPreferVulkan": "True",
            "FFlagDebugForceFutureIsBrightPhase3": "True",
            "FStringCustomTestFlag": "Active",
            "FFlagCorruptedBool": "Active"
        }"#;

        let result = FastFlagManager::save_from_json(json_input, &mut config, Some(&temp_dir));
        assert!(result.is_ok());
        let (count, saved_path) = result.unwrap();
        // Corrupted bool FFlagCorruptedBool="Active" is stripped without injecting extra keys
        assert_eq!(count, 4);
        assert!(saved_path.is_file());

        // Verify config synchronization & sanitization
        assert_eq!(config.target_fps, 360);
        assert_eq!(config.rendering_api, RenderingApi::Vulkan);
        assert_eq!(config.lighting_technology, LightingTech::FutureIsBright);
        assert_eq!(config.custom_flags.get("FStringCustomTestFlag"), Some(&json!("Active")));
        assert!(!config.custom_flags.contains_key("FFlagCorruptedBool"));
    }

    #[test]
    fn test_invalid_json_rejection() {
        let mut config = AppConfig::default();
        let bad_json = r#"{"DFIntTaskSchedulerTargetFps": 144, broken json"#;
        let result = FastFlagManager::save_from_json(bad_json, &mut config, None);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("JSON Syntax Error"));
    }

    #[test]
    fn test_invalid_json_does_not_corrupt_disk_file() {
        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_test_no_corrupt_{}", std::process::id()));
        let settings_dir = temp_dir.join("ClientSettings");
        let _ = fs::create_dir_all(&settings_dir);
        let target_file = settings_dir.join("ClientAppSettings.json");

        let good_json = "{\n  \"DFIntTaskSchedulerTargetFps\": 144,\n  \"FFlagDebugDisplayFPS\": \"True\"\n}";
        fs::write(&target_file, good_json).unwrap();

        let mut config = AppConfig::default();
        let bad_json = r#"{"DFIntTaskSchedulerTargetFps": 144, broken_json..."#;

        // Attempting to save bad JSON
        let result = FastFlagManager::save_from_json(bad_json, &mut config, Some(&temp_dir));
        assert!(result.is_err());

        // Confirm on-disk file is still intact and not corrupted
        let current_disk = fs::read_to_string(&target_file).unwrap();
        assert_eq!(current_disk, good_json);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_update_preset_in_json_preserves_custom_flags() {
        let raw = r#"{
  "CustomFlagAlpha": "KeepMe",
  "DFIntTaskSchedulerTargetFps": 60,
  "SpecialNumeric": 42
}"#;

        // Update FPS to 165
        let updated = FastFlagManager::update_preset_in_json(raw, &PresetUpdate::Fps(165))
            .expect("Update should succeed");
        assert!(updated.contains("\"DFIntTaskSchedulerTargetFps\": 165"));
        assert!(updated.contains("\"CustomFlagAlpha\": \"KeepMe\""));
        assert!(updated.contains("\"SpecialNumeric\": 42"));

        // Update Rendering to Vulkan
        let updated_vulkan = FastFlagManager::update_preset_in_json(&updated, &PresetUpdate::Rendering(RenderingApi::Vulkan))
            .expect("Update should succeed");
        assert!(updated_vulkan.contains("\"FFlagDebugGraphicsPreferVulkan\": \"True\""));
        assert!(updated_vulkan.contains("\"CustomFlagAlpha\": \"KeepMe\""));
    }

    #[test]
    fn test_apply_to_version_preserves_existing_custom_flags() {
        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_test_preserve_{}", std::process::id()));
        let settings_dir = temp_dir.join("ClientSettings");
        let _ = fs::create_dir_all(&settings_dir);
        let target_file = settings_dir.join("ClientAppSettings.json");

        // Write existing file with custom flags
        let existing = r#"{
  "CustomPreservedFlag": "ImportantValue",
  "DFIntTaskSchedulerTargetFps": 60
}"#;
        fs::write(&target_file, existing).unwrap();

        let mut config = AppConfig::default();
        config.target_fps = 240;

        FastFlagManager::apply_to_version(&temp_dir, &config).expect("apply_to_version should succeed");

        let content = fs::read_to_string(&target_file).unwrap();
        assert!(content.contains("\"CustomPreservedFlag\": \"ImportantValue\""));
        assert!(content.contains("\"DFIntTaskSchedulerTargetFps\": 240"));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_sync_config_from_flags_map_automatic_and_default() {
        let mut config = AppConfig::default();
        config.rendering_api = RenderingApi::Vulkan;
        config.lighting_technology = LightingTech::FutureIsBright;

        // Flags with no overrides
        let empty_map = serde_json::Map::new();
        FastFlagManager::sync_config_from_flags_map(&empty_map, &mut config);

        assert_eq!(config.rendering_api, RenderingApi::Automatic);
        assert_eq!(config.lighting_technology, LightingTech::Default);
    }

    #[test]
    fn test_append_flags_from_json() {
        let existing = r#"{
  "FFlagExisting": "True",
  "DFIntTaskSchedulerTargetFps": 60
}"#;
        let imported = r#"{
  "FFlagNewAwesomeFlag": "True",
  "DFIntTaskSchedulerTargetFps": 144
}"#;
        let (merged, count) = FastFlagManager::append_flags_from_json(existing, imported).unwrap();
        assert_eq!(count, 2);
        assert!(merged.contains("\"FFlagExisting\": \"True\""));
        assert!(merged.contains("\"FFlagNewAwesomeFlag\": \"True\""));
        assert!(merged.contains("\"DFIntTaskSchedulerTargetFps\": 144"));

        // Nested ClientAppSettings import test
        let nested_import = r#"{
  "ClientAppSettings": {
    "FFlagNestedFlag": "False"
  }
}"#;
        let (merged2, count2) = FastFlagManager::append_flags_from_json(&merged, nested_import).unwrap();
        assert_eq!(count2, 1);
        assert!(merged2.contains("\"FFlagNestedFlag\": \"False\""));
    }

    #[test]
    fn test_sanitize_vulkan_override() {
        let mut flags = serde_json::Map::new();
        flags.insert("FFlagDebugGraphicsPreferVulkan".to_string(), json!("True"));
        FastFlagManager::sanitize_flags_map(&mut flags);
        assert_eq!(flags.get("FFlagDebugGraphicsPreferVulkan"), Some(&json!("True")));
        assert_eq!(flags.get("FFlagDebugGraphicsDisableVulkan"), Some(&json!("False")));
    }

    #[test]
    fn test_sanitize_task_scheduler_fps() {
        let mut flags = serde_json::Map::new();
        flags.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(-10));
        FastFlagManager::sanitize_flags_map(&mut flags);
        assert_eq!(flags.get("DFIntTaskSchedulerTargetFps"), Some(&json!(240)));

        // Test user-specified 0 FPS target is strictly preserved as 0
        let mut flags_zero = serde_json::Map::new();
        flags_zero.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(0));
        FastFlagManager::sanitize_flags_map(&mut flags_zero);
        assert_eq!(flags_zero.get("DFIntTaskSchedulerTargetFps"), Some(&json!(0)));

        // Test Uncapped 9999 is preserved
        let mut flags_uncapped = serde_json::Map::new();
        flags_uncapped.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(crate::config::UNLIMITED_FPS));
        FastFlagManager::sanitize_flags_map(&mut flags_uncapped);
        assert_eq!(flags_uncapped.get("DFIntTaskSchedulerTargetFps"), Some(&json!(crate::config::UNLIMITED_FPS)));

        // Test broken 2147483647 normalizes to 9999
        let mut flags_broken = serde_json::Map::new();
        flags_broken.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(2147483647));
        FastFlagManager::sanitize_flags_map(&mut flags_broken);
        assert_eq!(flags_broken.get("DFIntTaskSchedulerTargetFps"), Some(&json!(crate::config::UNLIMITED_FPS)));
    }

    #[test]
    fn test_zero_fps_and_uncapped_differentiation_in_sync_and_generation() {
        // 1. Generation
        let mut config_zero = AppConfig::default();
        config_zero.target_fps = 0;
        let flags_zero = FastFlagManager::generate_flags(&config_zero);
        assert_eq!(flags_zero.get("DFIntTaskSchedulerTargetFps"), Some(&json!(0)));

        let mut config_uncapped = AppConfig::default();
        config_uncapped.target_fps = crate::config::UNLIMITED_FPS;
        let flags_uncapped = FastFlagManager::generate_flags(&config_uncapped);
        assert_eq!(flags_uncapped.get("DFIntTaskSchedulerTargetFps"), Some(&json!(crate::config::UNLIMITED_FPS)));

        // 2. Sync from flags map
        let mut map_zero = serde_json::Map::new();
        map_zero.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(0));
        let mut cfg = AppConfig::default();
        FastFlagManager::sync_config_from_flags_map(&map_zero, &mut cfg);
        assert_eq!(cfg.target_fps, 0);

        let mut map_uncapped = serde_json::Map::new();
        map_uncapped.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(crate::config::UNLIMITED_FPS));
        FastFlagManager::sync_config_from_flags_map(&map_uncapped, &mut cfg);
        assert_eq!(cfg.target_fps, crate::config::UNLIMITED_FPS);

        let mut map_broken = serde_json::Map::new();
        map_broken.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(2147483647));
        FastFlagManager::sync_config_from_flags_map(&map_broken, &mut cfg);
        assert_eq!(cfg.target_fps, crate::config::UNLIMITED_FPS);
    }

    #[test]
    fn test_apply_to_version_cleans_obsolete_presets_when_switched_to_automatic() {
        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_test_auto_clean_{}", std::process::id()));
        let settings_dir = temp_dir.join("ClientSettings");
        let _ = fs::create_dir_all(&settings_dir);
        let target_file = settings_dir.join("ClientAppSettings.json");

        // Existing file had D3D11 and FutureIsBright flags
        let existing = r#"{
  "FFlagDebugGraphicsPreferD3D11": "True",
  "FFlagDebugGraphicsDisableVulkan": "True",
  "FFlagDebugForceFutureIsBrightPhase3": "True",
  "DFIntTaskSchedulerTargetFps": 144
}"#;
        fs::write(&target_file, existing).unwrap();

        // New config switches back to Automatic rendering and Default lighting
        let mut config = AppConfig::default();
        config.rendering_api = RenderingApi::Automatic;
        config.lighting_technology = LightingTech::Default;
        config.target_fps = 60;

        FastFlagManager::apply_to_version(&temp_dir, &config).unwrap();

        let updated = fs::read_to_string(&target_file).unwrap();
        assert!(!updated.contains("FFlagDebugGraphicsPreferD3D11"), "Old D3D11 flag must be removed");
        assert!(!updated.contains("FFlagDebugGraphicsDisableVulkan"), "Old Vulkan disable flag must be removed");
        assert!(!updated.contains("FFlagDebugForceFutureIsBrightPhase3"), "Old FIB flag must be removed");
        assert!(updated.contains("\"DFIntTaskSchedulerTargetFps\": 60"));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_generate_and_sync_performance_flags() {
        let mut config = AppConfig::default();
        config.texture_quality = TextureQuality::High;
        config.msaa_antialiasing = MsaaLevel::X4;
        config.disable_post_fx = true;
        config.disable_terrain_grass = true;

        let flags = FastFlagManager::generate_flags(&config);
        assert_eq!(flags.get("DFFlagTextureQualityOverrideEnabled"), Some(&json!("True")));
        assert_eq!(flags.get("DFIntTextureQualityOverride"), Some(&json!(3)));
        assert_eq!(flags.get("FIntAntialiasingQuality"), Some(&json!(4)));
        assert_eq!(flags.get("FFlagDisablePostFx"), Some(&json!("True")));
        assert_eq!(flags.get("FIntFRMMaxGrassDistance"), Some(&json!(0)));
        assert_eq!(flags.get("FIntFRMMinGrassDistance"), Some(&json!(0)));

        // Test roundtrip sync
        let mut map = serde_json::Map::new();
        for (k, v) in flags {
            map.insert(k, v);
        }
        let mut synced_config = AppConfig::default();
        FastFlagManager::sync_config_from_flags_map(&map, &mut synced_config);

        assert_eq!(synced_config.texture_quality, TextureQuality::High);
        assert_eq!(synced_config.msaa_antialiasing, MsaaLevel::X4);
        assert!(synced_config.disable_post_fx);
        assert!(synced_config.disable_terrain_grass);
    }

    #[test]
    fn test_generate_and_sync_nostalgia_flags() {
        let mut config = AppConfig::default();
        config.menu_style = MenuStyle::Classic2020;
        config.classic_bubble_chat = true;
        config.disable_facial_animation = true;

        let flags = FastFlagManager::generate_flags(&config);
        assert_eq!(flags.get("FFlagEnableInGameMenuChrome"), Some(&json!("False")));
        assert_eq!(flags.get("FFlagDisableNewIGMinDUA"), Some(&json!("True")));
        assert_eq!(flags.get("FFlagEnableBubbleChatFromChatService"), Some(&json!("False")));
        assert_eq!(flags.get("FFlagDisableFaceAnim"), Some(&json!("True")));
        assert_eq!(flags.get("DFFlagEnableDynamicHeadByDefault"), Some(&json!("False")));
        assert_eq!(flags.get("DFIntAnimationLodFacsDistanceMin"), Some(&json!(0)));
        assert_eq!(flags.get("DFIntAnimationLodFacsDistanceMax"), Some(&json!(0)));
        assert_eq!(flags.get("DFIntAnimationLodFacsVisibilityDenominator"), Some(&json!(0)));

        // Test roundtrip sync
        let mut map = serde_json::Map::new();
        for (k, v) in flags {
            map.insert(k, v);
        }
        let mut synced_config = AppConfig::default();
        FastFlagManager::sync_config_from_flags_map(&map, &mut synced_config);

        assert_eq!(synced_config.menu_style, MenuStyle::Classic2020);
        assert!(synced_config.classic_bubble_chat);
        assert!(synced_config.disable_facial_animation);
    }

    #[test]
    fn test_generate_and_sync_network_flags() {
        let mut config = AppConfig::default();
        config.physics_send_rate = PhysicsSendRate::Hz60;
        config.network_prediction_mode = NetworkPredictionMode::LowLatency;
        config.high_throughput_packets = true;

        let flags = FastFlagManager::generate_flags(&config);
        assert_eq!(flags.get("DFIntS2PhysicsSenderRate"), Some(&json!(60)));
        assert_eq!(flags.get("DFIntMaxAcceptableUpdateDelay"), Some(&json!(1)));
        assert_eq!(flags.get("DFIntClientPacketMaxDelayMs"), Some(&json!(1)));
        assert_eq!(flags.get("DFIntLargePacketQueueSizeCutoffMB"), Some(&json!(1000)));
        assert!(!flags.contains_key("FFlagOptimizeNetwork"));

        // Test roundtrip sync
        let mut map = serde_json::Map::new();
        for (k, v) in flags {
            map.insert(k, v);
        }
        let mut synced_config = AppConfig::default();
        FastFlagManager::sync_config_from_flags_map(&map, &mut synced_config);

        assert_eq!(synced_config.physics_send_rate, PhysicsSendRate::Hz60);
        assert_eq!(synced_config.network_prediction_mode, NetworkPredictionMode::LowLatency);
        assert!(synced_config.high_throughput_packets);
    }

    #[test]
    fn test_apply_to_version_cleans_new_presets_when_reverted_to_default() {
        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_test_clean_new_presets_{}", std::process::id()));
        let settings_dir = temp_dir.join("ClientSettings");
        let _ = fs::create_dir_all(&settings_dir);
        let target_file = settings_dir.join("ClientAppSettings.json");

        let existing = r#"{
  "DFFlagTextureQualityOverrideEnabled": "True",
  "DFIntTextureQualityOverride": 3,
  "FIntAntialiasingQuality": 4,
  "FFlagDisablePostFx": "True",
  "FIntFRMMaxGrassDistance": 0,
  "FFlagEnableInGameMenuChrome": "False",
  "FFlagDisableNewIGMinDUA": "True",
  "FFlagEnableBubbleChatFromChatService": "False",
  "FFlagDisableFaceAnim": "True",
  "DFIntS2PhysicsSenderRate": 60,
  "DFIntMaxAcceptableUpdateDelay": 1,
  "DFIntLargePacketQueueSizeCutoffMB": 1000,
  "FFlagOptimizeNetwork": "True",
  "CustomPreserved": "StillHere"
}"#;
        fs::write(&target_file, existing).unwrap();

        // New default config
        let config = AppConfig::default();
        FastFlagManager::apply_to_version(&temp_dir, &config).unwrap();

        let updated = fs::read_to_string(&target_file).unwrap();
        assert!(!updated.contains("DFFlagTextureQualityOverrideEnabled"));
        assert!(!updated.contains("DFIntTextureQualityOverride"));
        assert!(!updated.contains("FIntAntialiasingQuality"));
        assert!(!updated.contains("FFlagDisablePostFx"));
        assert!(!updated.contains("FIntFRMMaxGrassDistance"));
        assert!(!updated.contains("FFlagEnableInGameMenuChrome"));
        assert!(!updated.contains("FFlagDisableNewIGMinDUA"));
        assert!(!updated.contains("FFlagEnableBubbleChatFromChatService"));
        assert!(!updated.contains("FFlagDisableFaceAnim"));
        assert!(!updated.contains("DFIntS2PhysicsSenderRate"));
        assert!(!updated.contains("DFIntMaxAcceptableUpdateDelay"));
        assert!(!updated.contains("DFIntLargePacketQueueSizeCutoffMB"));
        assert!(!updated.contains("FFlagOptimizeNetwork"));
        assert!(updated.contains("\"CustomPreserved\": \"StillHere\""));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_apply_to_studio_version_creates_and_preserves() {
        let temp_dir = std::env::temp_dir().join(format!("test_studio_flags_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);
        let settings_dir = temp_dir.join("ClientSettings");
        let target_file = settings_dir.join("ClientAppSettings.json");

        // Seed with a pre-existing custom Studio flag
        let _ = fs::create_dir_all(&settings_dir);
        fs::write(
            &target_file,
            r#"{"StudioCustomFlag": "True", "DFIntTaskSchedulerTargetFps": "0"}"#,
        )
        .unwrap();

        let mut config = AppConfig::default();
        config.target_fps = 144;
        config.rendering_api = RenderingApi::Vulkan;
        config.custom_flags.insert("FFlagStudioScripterPreset".to_string(), json!("True"));

        let injected_path = FastFlagManager::apply_to_studio_version(&temp_dir, &config)
            .expect("apply_to_studio_version must succeed");
        assert_eq!(injected_path, target_file);
        assert!(target_file.is_file(), "ClientAppSettings.json must exist in Studio dir");

        let content = fs::read_to_string(&target_file).unwrap();
        let parsed: serde_json::Map<String, Value> = serde_json::from_str(&content).unwrap();

        // 1. Target FPS must be 144
        assert_eq!(parsed.get("DFIntTaskSchedulerTargetFps"), Some(&json!(144)));
        // 2. Vulkan flags must be active
        assert_eq!(parsed.get("FFlagDebugGraphicsPreferVulkan"), Some(&json!("True")));
        // 3. User custom flag must be active
        assert_eq!(parsed.get("FFlagStudioScripterPreset"), Some(&json!("True")));
        // 4. Pre-existing custom flag must be preserved
        assert_eq!(parsed.get("StudioCustomFlag"), Some(&json!("True")));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_resolve_studio_client_app_settings_path() {
        let temp_dir = std::env::temp_dir().join(format!("test_resolve_studio_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);

        let resolved = FastFlagManager::resolve_studio_client_app_settings_path(Some(&temp_dir));
        assert_eq!(
            resolved,
            Some(temp_dir.join("ClientSettings").join("ClientAppSettings.json"))
        );

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_separate_studio_fastflags_profile_isolation() {
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                Paths::set_test_oxidestrap_dir(None);
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let temp_dir = std::env::temp_dir().join(format!("test_isolated_studio_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_dir);
        let _ = fs::create_dir_all(&temp_dir);
        let _guard = Guard(temp_dir.clone());
        Paths::set_test_oxidestrap_dir(Some(temp_dir.join("ox")));

        let mut config = AppConfig::default();
        config.custom_flags.insert("FFlagPlayerOnlySetting".to_string(), json!("True"));

        let studio_json = r#"{
  "DFIntTaskSchedulerTargetFps": 240,
  "FFlagStudioDedicatedFlag": "True"
}"#;
        let (count, saved_path) = FastFlagManager::save_studio_from_json(studio_json, &mut config, Some(&temp_dir))
            .expect("save_studio_from_json must succeed");
        assert!(count >= 2);
        assert!(saved_path.is_file());

        // Verify Player custom_flags was NOT overwritten by Studio flags
        assert_eq!(config.custom_flags.get("FFlagPlayerOnlySetting"), Some(&json!("True")));
        assert!(!config.custom_flags.contains_key("FFlagStudioDedicatedFlag"));
        assert_eq!(config.studio_custom_flags.get("FFlagStudioDedicatedFlag"), Some(&json!("True")));

        // Verify apply_to_studio_version uses the independent Studio profile
        let applied_path = FastFlagManager::apply_to_studio_version(&temp_dir, &config).unwrap();
        let disk_text = fs::read_to_string(&applied_path).unwrap();
        let parsed: serde_json::Map<String, Value> = serde_json::from_str(&disk_text).unwrap();
        assert_eq!(parsed.get("FFlagStudioDedicatedFlag"), Some(&json!("True")));
        assert!(!parsed.contains_key("FFlagPlayerOnlySetting"));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_network_boost_profiles_player_favored_bundles() {
        let mut config = AppConfig::default();
        let base_json = r#"{"DFIntTaskSchedulerTargetFps": 9999, "FFlagOptimizeNetwork": "True", "DFIntDebugFRMQualityLevelOverride": 1}"#;

        // 1. Competitive Hit-Reg (18 real engine tweaks, zero fake flags, zero graphics downgrades)
        let (comp_json, comp_count) = FastFlagManager::apply_network_boost_profile(
            base_json,
            &mut config,
            NetworkBoostProfile::CompetitiveHitReg,
        )
        .unwrap();
        assert_eq!(comp_count, 18);
        assert!(!comp_json.contains("FFlagOptimizeNetwork"));
        assert!(!comp_json.contains("FFlagOptimizeNetworkTransport"));
        assert!(!comp_json.contains("FFlagOptimizeNetworkRouting"));
        assert!(!comp_json.contains("DFIntDebugFRMQualityLevelOverride"));
        assert!(!comp_json.contains("FFlagDebugGraphicsPreferD3D11"));
        assert_eq!(
            FastFlagManager::detect_active_network_boost(&comp_json),
            Some(NetworkBoostProfile::CompetitiveHitReg)
        );
        assert_eq!(config.physics_send_rate, PhysicsSendRate::Hz60);
        assert_eq!(config.network_prediction_mode, NetworkPredictionMode::LowLatency);
        assert_eq!(config.active_network_boost.as_deref(), Some("CompetitiveHitReg"));

        // 2. Max Responsiveness (28 real engine tweaks, zero fake flags, zero graphics quality lock)
        let (max_json, max_count) = FastFlagManager::apply_network_boost_profile(
            &comp_json,
            &mut config,
            NetworkBoostProfile::MaxResponsiveness,
        )
        .unwrap();
        assert_eq!(max_count, 28);
        assert!(!max_json.contains("FFlagOptimizeNetwork"));
        assert!(!max_json.contains("DFIntDebugFRMQualityLevelOverride"));
        assert!(!max_json.contains("DFIntCSGLevelOfDetailSwitchingDistance"));
        assert!(!max_json.contains("FFlagDebugGraphicsPreferD3D11"));
        assert!(max_json.contains("DFIntPhysicsSenderMaxBandwidthBps"));
        assert!(max_json.contains("DFIntDataSenderRate"));
        assert_eq!(
            FastFlagManager::detect_active_network_boost(&max_json),
            Some(NetworkBoostProfile::MaxResponsiveness)
        );
        assert_eq!(config.active_network_boost.as_deref(), Some("MaxResponsiveness"));

        // 3. Smooth Anti-Jitter (16 real engine tweaks, zero fake flags, zero graphics downgrades)
        let (smooth_json, smooth_count) = FastFlagManager::apply_network_boost_profile(
            &max_json,
            &mut config,
            NetworkBoostProfile::SmoothAntiJitter,
        )
        .unwrap();
        assert_eq!(smooth_count, 16);
        assert!(!smooth_json.contains("FFlagOptimizeNetwork"));
        assert!(!smooth_json.contains("DFIntDebugFRMQualityLevelOverride"));
        assert!(!smooth_json.contains("FFlagDebugGraphicsPreferD3D11"));
        assert_eq!(
            FastFlagManager::detect_active_network_boost(&smooth_json),
            Some(NetworkBoostProfile::SmoothAntiJitter)
        );
        assert_eq!(config.network_prediction_mode, NetworkPredictionMode::HighSmoothing);
        assert!(config.high_throughput_packets);
        assert_eq!(config.active_network_boost.as_deref(), Some("SmoothAntiJitter"));

        // 4. Vanilla Reset preserves unrelated flags & clears active profile
        let (vanilla_json, _) = FastFlagManager::apply_network_boost_profile(
            &smooth_json,
            &mut config,
            NetworkBoostProfile::VanillaDefault,
        )
        .unwrap();
        assert_eq!(FastFlagManager::detect_active_network_boost(&vanilla_json), None);
        assert_eq!(config.active_network_boost, None);
        assert!(vanilla_json.contains("DFIntTaskSchedulerTargetFps"));
    }

    #[test]
    fn test_max_responsiveness_persists_across_save_reload_and_studio_sync() {
        let base_dir = std::env::temp_dir().join(format!("test_boost_persist_{}", std::process::id()));
        let player_ver_dir = base_dir.join("player_ver");
        let studio_ver_dir = base_dir.join("studio_ver");
        let xml_path = base_dir.join("GlobalBasicSettings_13.xml");
        let _ = fs::remove_dir_all(&base_dir);
        let _ = fs::create_dir_all(&player_ver_dir);
        let _ = fs::create_dir_all(&studio_ver_dir);

        let mut config = AppConfig::default();
        config.target_fps = 9999;
        config.rendering_api = RenderingApi::Vulkan;
        let initial_json = FastFlagManager::generate_flags_pretty_json(&config);

        // Apply Max Responsiveness & Zero Delay while RenderingApi::Vulkan is active
        let (boosted_json, boost_count) = FastFlagManager::apply_network_boost_profile(
            &initial_json,
            &mut config,
            NetworkBoostProfile::MaxResponsiveness,
        )
        .unwrap();
        assert_eq!(boost_count, 28);
        assert_eq!(
            config.rendering_api,
            RenderingApi::Vulkan,
            "1-Click Booster must NEVER switch Vulkan to Direct3D 11"
        );
        assert!(boosted_json.contains("\"FFlagDebugGraphicsPreferVulkan\": \"True\""));
        assert!(!boosted_json.contains("\"FFlagDebugGraphicsPreferD3D11\": \"True\""));
        assert!(!boosted_json.contains("DFIntDebugFRMQualityLevelOverride"));

        // Seed valid Roblox XML (OxideStrap never fabricates stub XMLs when missing)
        fs::write(
            &xml_path,
            "<roblox version=\"4\"><Item class=\"UserGameSettings\"><Properties><int name=\"FramerateCap\">60</int></Properties></Item></roblox>",
        )
        .unwrap();

        // Save Player JSON to disk
        FastFlagManager::save_from_json(&boosted_json, &mut config, Some(&player_ver_dir)).unwrap();
        FastFlagManager::apply_engine_xml_boost_profile_at(
            config.target_fps,
            Some(NetworkBoostProfile::MaxResponsiveness),
            &xml_path,
        )
        .unwrap();

        // Simulate Studio sync running on startup (must NOT overwrite Player settings!)
        config.studio_custom_flags.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(9999));
        FastFlagManager::apply_to_studio_version(&studio_ver_dir, &config).unwrap();

        // Simulate close & reopen: reload from Player disk + re-run apply_to_version (playing a game!)
        let (reloaded_json, _) = FastFlagManager::get_live_flags_json(&config, Some(&player_ver_dir));
        assert_eq!(
            FastFlagManager::detect_active_network_boost(&reloaded_json),
            Some(NetworkBoostProfile::MaxResponsiveness),
            "Max Responsiveness profile must remain active after close, Studio sync, and reopen"
        );

        let mut reloaded_config = AppConfig::default();
        let parsed: serde_json::Map<String, Value> = serde_json::from_str(&reloaded_json).unwrap();
        FastFlagManager::sync_config_from_flags_map(&parsed, &mut reloaded_config);
        assert_eq!(reloaded_config.active_network_boost.as_deref(), Some("MaxResponsiveness"));
        assert_eq!(reloaded_config.rendering_api, RenderingApi::Vulkan);

        // Simulate legacy custom_flags remnant (e.g. DFIntDebugFRMQualityLevelOverride=1) before launching game
        reloaded_config
            .custom_flags
            .insert("DFIntDebugFRMQualityLevelOverride".to_string(), json!(1));

        // After apply_to_version (website Play / Launch Roblox), BOTH Vulkan AND MaxResponsiveness stay 100% intact
        // and any stale DFIntDebugFRMQualityLevelOverride graphics lock is scrubbed!
        FastFlagManager::apply_to_version(&player_ver_dir, &reloaded_config).unwrap();
        let (post_launch_json, _) = FastFlagManager::get_live_flags_json(&reloaded_config, Some(&player_ver_dir));
        assert_eq!(
            FastFlagManager::detect_active_network_boost(&post_launch_json),
            Some(NetworkBoostProfile::MaxResponsiveness)
        );
        assert!(
            post_launch_json.contains("\"FFlagDebugGraphicsPreferVulkan\": \"True\""),
            "Vulkan MUST stay active after playing a game (apply_to_version)"
        );
        assert!(
            !post_launch_json.contains("\"FFlagDebugGraphicsPreferD3D11\": \"True\""),
            "Direct3D 11 MUST NOT overwrite Vulkan on game launch"
        );
        assert!(
            !post_launch_json.contains("DFIntDebugFRMQualityLevelOverride"),
            "Graphics quality lock MUST NOT be injected"
        );

        // Verify GlobalBasicSettings_13.xml keeps GraphicsOptimizationMode=1 (full native graphics quality)
        let xml_text = fs::read_to_string(&xml_path).unwrap();
        assert!(xml_text.contains("<int name=\"FramerateCap\">9999</int>"));
        assert!(xml_text.contains("<token name=\"GraphicsOptimizationMode\">1</token>"));
        assert!(xml_text.contains("<bool name=\"MicroProfilerWebServerEnabled\">false</bool>"));

        let _ = fs::remove_dir_all(&base_dir);
    }

    #[test]
    fn test_apply_engine_xml_boost_profile_single_pass_idempotent() {
        let base_dir = std::env::temp_dir().join(format!("oxidestrap_xml_single_pass_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base_dir);
        fs::create_dir_all(&base_dir).unwrap();

        let xml_path = base_dir.join("GlobalBasicSettings_13.xml");
        fs::write(
            &xml_path,
            "<roblox version=\"4\"><Item class=\"UserGameSettings\"><Properties><int name=\"FramerateCap\">60</int></Properties></Item></roblox>",
        )
        .unwrap();
        FastFlagManager::apply_engine_xml_boost_profile_at(
            9999,
            Some(NetworkBoostProfile::MaxResponsiveness),
            &xml_path,
        )
        .unwrap();

        let first_content = fs::read_to_string(&xml_path).unwrap();
        assert!(first_content.contains("<int name=\"FramerateCap\">9999</int>"));
        assert!(first_content.contains("<token name=\"GraphicsOptimizationMode\">1</token>"));
        assert!(first_content.contains("<bool name=\"MicroProfilerWebServerEnabled\">false</bool>"));
        assert!(first_content.contains("<bool name=\"OnScreenProfilerEnabled\">false</bool>"));

        let mod_1 = fs::metadata(&xml_path).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));

        // Second pass with identical values must skip disk write completely
        FastFlagManager::apply_engine_xml_boost_profile_at(
            9999,
            Some(NetworkBoostProfile::MaxResponsiveness),
            &xml_path,
        )
        .unwrap();
        assert_eq!(fs::metadata(&xml_path).unwrap().modified().unwrap(), mod_1);

        let _ = fs::remove_dir_all(&base_dir);
    }

    #[test]
    fn test_xml_framerate_cap_clamps_zero_to_one() {
        let base_dir = std::env::temp_dir().join(format!("oxidestrap_xml_zero_clamp_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base_dir);
        fs::create_dir_all(&base_dir).unwrap();

        let baseline = "<roblox version=\"4\"><Item class=\"UserGameSettings\"><Properties><int name=\"FramerateCap\">60</int></Properties></Item></roblox>";
        let xml_path = base_dir.join("GlobalBasicSettings_13.xml");
        fs::write(&xml_path, baseline).unwrap();
        FastFlagManager::update_global_basic_settings_at(0, &xml_path).unwrap();
        let basic_xml = fs::read_to_string(&xml_path).unwrap();
        assert!(basic_xml.contains("<int name=\"FramerateCap\">1</int>"));
        assert!(!basic_xml.contains("<int name=\"FramerateCap\">0</int>"));

        let boost_xml_path = base_dir.join("GlobalBasicSettings_boost.xml");
        fs::write(&boost_xml_path, baseline).unwrap();
        FastFlagManager::apply_engine_xml_boost_profile_at(0, Some(NetworkBoostProfile::CompetitiveHitReg), &boost_xml_path)
            .unwrap();
        let boost_xml = fs::read_to_string(&boost_xml_path).unwrap();
        assert!(boost_xml.contains("<int name=\"FramerateCap\">1</int>"));
        assert!(!boost_xml.contains("<int name=\"FramerateCap\">0</int>"));

        let _ = fs::remove_dir_all(&base_dir);
    }

    #[test]
    fn test_studio_flags_isolation_and_commented_preset_update() {
        let mut config = AppConfig::default();
        config.target_fps = 120;
        config.studio_custom_flags.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(9999));
        config.studio_custom_flags.insert("FFlagStudioOnly".to_string(), json!("True"));

        let studio_flags = FastFlagManager::generate_studio_flags(&config);
        assert_eq!(studio_flags.get("DFIntTaskSchedulerTargetFps"), Some(&json!(9999)));
        assert_eq!(studio_flags.get("FFlagStudioOnly"), Some(&json!("True")));
        // Removing DFIntTaskSchedulerTargetFps from studio_custom_flags must not re-inject Player's 120 FPS
        config.studio_custom_flags.remove("DFIntTaskSchedulerTargetFps");
        let studio_flags_no_fps = FastFlagManager::generate_studio_flags(&config);
        assert!(!studio_flags_no_fps.contains_key("DFIntTaskSchedulerTargetFps"));

        // Validate commented JSON updates work smoothly while dragging sliders
        let commented = "{\n  // Target FPS\n  \"DFIntTaskSchedulerTargetFps\": 9999\n}";
        let updated = FastFlagManager::update_preset_in_json(
            commented,
            &PresetUpdate::Fps(240),
        )
        .expect("Commented JSON must accept FPS update");
        assert!(updated.contains("\"DFIntTaskSchedulerTargetFps\": 240"));
    }

    #[test]
    fn test_audit_flags_allowlist_reports_dropped_and_active_keys() {
        let raw = r#"{
            "DFIntTaskSchedulerTargetFps": 240,
            "FFlagDisablePostFx": "True",
            "DFIntConnectionMTUSize": 1396,
            "CustomExperimentalFlag": "True"
        }"#;
        let report = FastFlagManager::audit_flags_allowlist(raw, false);
        assert_eq!(report.total_flags, 4);
        assert_eq!(report.xml_or_gpu_backed, 1);
        assert_eq!(report.honored_local, 1);
        assert_eq!(report.may_be_dropped, vec!["DFIntConnectionMTUSize".to_string()]);
        assert_eq!(report.unknown_custom, vec!["CustomExperimentalFlag".to_string()]);

        let studio_report = FastFlagManager::audit_flags_allowlist(raw, true);
        assert_eq!(studio_report.may_be_dropped.len(), 0);
    }

    #[test]
    fn test_fastflag_undo_history_multistep_dedup_capacity_and_truncate() {
        let mut h = FastFlagUndoHistory::with_capacity("{\"A\": 1}".to_string(), 3);
        assert!(!h.can_undo());
        assert!(!h.can_redo());

        // Consecutive duplicate is ignored
        assert!(!h.record("{\"A\": 1}"));
        assert_eq!(h.len(), 1);

        assert!(h.record("{\"A\": 2}"));
        assert!(h.record("{\"A\": 3}"));
        assert_eq!(h.len(), 3);
        assert!(h.can_undo());
        assert!(!h.can_redo());

        // Exceeding capacity drops oldest entry
        assert!(h.record("{\"A\": 4}"));
        assert_eq!(h.len(), 3);
        assert_eq!(h.current(), "{\"A\": 4}");

        assert_eq!(h.undo(), Some("{\"A\": 3}"));
        assert_eq!(h.undo(), Some("{\"A\": 2}"));
        assert_eq!(h.undo(), None);
        assert!(h.can_redo());

        // Recording after undo truncates the redo tail
        assert!(h.record("{\"A\": 99}"));
        assert!(!h.can_redo());
        assert_eq!(h.current(), "{\"A\": 99}");
        assert_eq!(h.undo(), Some("{\"A\": 2}"));
        assert_eq!(h.redo(), Some("{\"A\": 99}"));

        h.reset("{\"Reset\": true}".to_string());
        assert!(!h.can_undo());
        assert!(!h.can_redo());
        assert_eq!(h.current(), "{\"Reset\": true}");
    }

    #[test]
    fn test_preview_import_merge_diff_and_invalid_json_handling() {
        let existing = r#"{
            // Existing comment
            "DFIntTaskSchedulerTargetFps": 144,
            "FFlagDisablePostFx": "True",
            "FFlagKeepExisting": "True"
        }"#;
        let imported_nested = r#"{
            // Nested ClientAppSettings format
            "ClientAppSettings": {
                "DFIntTaskSchedulerTargetFps": 240,
                "FFlagDisablePostFx": "True",
                "FFlagDebugSkyGray": "True"
            }
        }"#;

        let diff = FastFlagManager::preview_import_merge(existing, imported_nested)
            .expect("Valid nested JSON should compute diff");
        assert_eq!(diff.added, vec![("FFlagDebugSkyGray".to_string(), json!("True"))]);
        assert_eq!(
            diff.modified,
            vec![FastFlagDiffChange {
                key: "DFIntTaskSchedulerTargetFps".to_string(),
                old_value: json!(144),
                new_value: json!(240),
            }]
        );
        assert!(diff.removed.is_empty());
        assert_eq!(diff.unchanged_count, 1);
        assert_eq!(diff.imported_count, 3);
        assert!(diff.merged_json.contains("\"FFlagKeepExisting\": \"True\""));
        assert!(diff.merged_json.contains("\"DFIntTaskSchedulerTargetFps\": 240"));
        assert!(diff.merged_json.contains("\"FFlagDebugSkyGray\": \"True\""));

        // Invalid existing JSON must return Err rather than silently wiping flags
        let err_existing = FastFlagManager::preview_import_merge("{ bad json", r#"{"A": 1}"#)
            .expect_err("Invalid existing JSON must return Err");
        assert!(err_existing.contains("Current editor"));

        // Invalid imported JSON must return Err
        let err_imported = FastFlagManager::preview_import_merge("{}", "[1, 2, 3]")
            .expect_err("Non-object imported JSON must return Err");
        assert!(err_imported.contains("JSON object"));
    }

    #[test]
    fn test_m3_item14_diff_status_and_incompatibility_classification() {
        use crate::fastflags::catalog::{FlagCategory, FlagScope, OnlineFlagItem};

        let mut player = serde_json::Map::new();
        player.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(240));
        player.insert("FFlagDebugGraphicsPreferVulkan".to_string(), json!("True"));
        player.insert("FFlagDisablePostFx".to_string(), json!("True"));
        player.insert("FFlagDebugGraphicsDisableDirect3D11".to_string(), json!("True"));
        player.insert("FFlagHandleAltEnterFullscreenManually".to_string(), json!("False"));
        player.insert("FFlagEnableInGameMenuChrome".to_string(), json!("False"));
        player.insert("FFlagOptimizeNetwork".to_string(), json!("True"));

        let mut studio = serde_json::Map::new();
        studio.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(120));
        studio.insert("FFlagDebugGraphicsPreferVulkan".to_string(), json!("True"));
        studio.insert("FFlagDebugSkyGray".to_string(), json!("True"));
        studio.insert("FFlagStudioRibbonBarV2".to_string(), json!("True"));
        studio.insert("FFlagCustomCatalogStudioFlag".to_string(), json!("True"));

        let catalog = vec![OnlineFlagItem {
            name: "FFlagCustomCatalogStudioFlag".to_string(),
            flag_type: "FFlag".to_string(),
            default_val_str: "False".to_string(),
            category: FlagCategory::Debug,
            scope: FlagScope::Studio,
            description: "Studio catalog flag".to_string(),
        }];

        let report = FastFlagManager::compute_player_studio_diff(&player, &studio, Some(&catalog));
        assert_eq!(report.same_count, 1); // FFlagDebugGraphicsPreferVulkan
        assert_eq!(report.different_count, 1); // DFIntTaskSchedulerTargetFps
        assert_eq!(report.only_player_count, 5);
        assert_eq!(report.only_studio_count, 3);
        assert_eq!(report.excluded_for_studio_count, 4); // DisableD3D11, AltEnter, InGameMenu, OptimizeNetwork
        assert_eq!(report.excluded_for_player_count, 2); // StudioRibbonBarV2, CustomCatalogStudioFlag

        let by_key = |k: &str| report.entries.iter().find(|e| e.key == k).unwrap();
        assert_eq!(by_key("FFlagDebugGraphicsPreferVulkan").status, FlagSyncDiffStatus::Same);
        assert!(!by_key("FFlagDebugGraphicsPreferVulkan").can_copy_to_studio());
        assert_eq!(by_key("DFIntTaskSchedulerTargetFps").status, FlagSyncDiffStatus::Different);
        assert!(by_key("DFIntTaskSchedulerTargetFps").can_copy_to_studio());
        assert!(by_key("DFIntTaskSchedulerTargetFps").can_copy_to_player());
        assert!(by_key("FFlagDisablePostFx").can_copy_to_studio());
        assert!(!by_key("FFlagDebugGraphicsDisableDirect3D11").can_copy_to_studio());
        assert!(!by_key("FFlagHandleAltEnterFullscreenManually").can_copy_to_studio());
        assert!(!by_key("FFlagEnableInGameMenuChrome").can_copy_to_studio());
        assert!(!by_key("FFlagOptimizeNetwork").can_copy_to_studio());
        assert!(by_key("FFlagDebugSkyGray").can_copy_to_player());
        assert!(!by_key("FFlagStudioRibbonBarV2").can_copy_to_player());
        assert!(!by_key("FFlagCustomCatalogStudioFlag").can_copy_to_player());
    }

    #[test]
    fn test_m3_item14_selective_and_bulk_bidirectional_sync() {
        let mut player = serde_json::Map::new();
        player.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(240));
        player.insert("FFlagDisablePostFx".to_string(), json!("True"));
        player.insert("FFlagDebugGraphicsDisableDirect3D11".to_string(), json!("True"));
        player.insert("FFlagHandleAltEnterFullscreenManually".to_string(), json!("False"));
        player.insert("FFlagEnableBubbleChatFromChatService".to_string(), json!("False"));

        let mut studio = serde_json::Map::new();
        studio.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(120));
        studio.insert("FFlagDebugSkyGray".to_string(), json!("True"));
        studio.insert("FFlagStudioRibbonBarV2".to_string(), json!("True"));

        // Selective Player -> Studio (asks for DisablePostFx + DisableDirect3D11)
        let sel_p2s = vec![
            "FFlagDisablePostFx".to_string(),
            "FFlagDebugGraphicsDisableDirect3D11".to_string(),
        ];
        let res_p2s = FastFlagManager::sync_player_to_studio_map(&player, &mut studio, Some(&sel_p2s));
        assert_eq!(res_p2s.copied_keys, vec!["FFlagDisablePostFx".to_string()]);
        assert_eq!(res_p2s.skipped_incompatible.len(), 1);
        assert_eq!(studio.get("FFlagDisablePostFx"), Some(&json!("True")));
        assert!(!studio.contains_key("FFlagDebugGraphicsDisableDirect3D11"));
        assert_eq!(studio.get("DFIntTaskSchedulerTargetFps"), Some(&json!(120))); // non-selected preserved

        // Bulk Studio -> Player
        let res_s2p = FastFlagManager::sync_studio_to_player_map(&studio, &mut player, None, None);
        assert!(res_s2p.copied_keys.contains(&"FFlagDebugSkyGray".to_string()));
        assert!(res_s2p.copied_keys.contains(&"DFIntTaskSchedulerTargetFps".to_string()));
        assert_eq!(res_s2p.skipped_incompatible.len(), 1);
        assert_eq!(res_s2p.skipped_incompatible[0].0, "FFlagStudioRibbonBarV2");
        assert_eq!(player.get("FFlagDebugSkyGray"), Some(&json!("True")));
        assert_eq!(player.get("DFIntTaskSchedulerTargetFps"), Some(&json!(120)));
        assert!(!player.contains_key("FFlagStudioRibbonBarV2"));
        // Existing Player-only flags preserved
        assert_eq!(player.get("FFlagEnableBubbleChatFromChatService"), Some(&json!("False")));
    }

    #[test]
    fn test_studio_xml_boost_parity_and_lossless_studio_preset_titlebar_safe() {
        let mut cfg = AppConfig::default();
        cfg.target_fps = 360;

        // Input contains user custom lighting flag plus Studio-breaking titlebar flags
        let raw = r#"{
            "FFlagDebugForceFutureIsBrightPhase3": "True",
            "FFlagDebugGraphicsDisableDirect3D11": "True",
            "FFlagHandleAltEnterFullscreenManually": "False"
        }"#;
        let (boosted, count) =
            FastFlagManager::apply_studio_lossless_boost_preset(raw, &cfg)
                .expect("studio lossless preset should succeed");
        assert_eq!(count, 7);
        let parsed: serde_json::Map<String, Value> =
            serde_json::from_str(&FastFlagManager::strip_json_comments(&boosted)).unwrap();

        assert_eq!(parsed.get("DFIntTaskSchedulerTargetFps"), Some(&json!(360)));
        assert_eq!(parsed.get("FFlagTaskSchedulerLimitTargetFpsTo240"), Some(&json!("False")));
        assert_eq!(parsed.get("FFlagTaskSchedulerLimitTargetFpsTo2402"), Some(&json!("False")));
        assert_eq!(parsed.get("FFlagEnableRefreshRateGuard"), Some(&json!("False")));
        assert_eq!(parsed.get("FIntTaskSchedulerThreadMin"), Some(&json!(4)));
        assert_eq!(
            parsed.get("DFIntRobloxTelemetryBatchedReporterTimerIntervalMs"),
            Some(&json!(120000))
        );
        assert_eq!(parsed.get("DFIntTelemetryProfilerFrequency"), Some(&json!(0)));
        // Visual lighting flag preserved untouched
        assert_eq!(parsed.get("FFlagDebugForceFutureIsBrightPhase3"), Some(&json!("True")));
        // Studio Qt6 titlebar-breaking flags scrubbed automatically
        assert!(!parsed.contains_key("FFlagDebugGraphicsDisableDirect3D11"));
        assert!(!parsed.contains_key("FFlagHandleAltEnterFullscreenManually"));

        // Studio XML parity via apply_engine_xml_boost_profile_at on an existing valid XML
        let temp_dir = std::env::temp_dir().join(format!(
            "test_studio_xml_parity_{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&temp_dir);
        let studio_xml = temp_dir.join("GlobalBasicSettings_13_Studio.xml");
        fs::write(
            &studio_xml,
            "<roblox version=\"4\"><Item class=\"UserGameSettings\"><Properties><int name=\"FramerateCap\">60</int></Properties></Item></roblox>",
        )
        .unwrap();
        FastFlagManager::apply_engine_xml_boost_profile_at(
            360,
            Some(NetworkBoostProfile::CompetitiveHitReg),
            &studio_xml,
        )
        .expect("studio xml write should succeed");
        let content = fs::read_to_string(&studio_xml).unwrap();
        assert!(content.contains("<int name=\"FramerateCap\">360</int>"));
        assert!(content.contains("<token name=\"GraphicsOptimizationMode\">1</token>"));
        assert!(content.contains("<bool name=\"MicroProfilerWebServerEnabled\">false</bool>"));
        assert!(content.contains("<bool name=\"OnScreenProfilerEnabled\">false</bool>"));
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_update_global_basic_settings_xml_only_and_boost_in_root() {
        // Public xml_only wrappers return Ok cleanly under test harness without touching host files
        assert!(FastFlagManager::update_global_basic_settings_xml_only(240).is_ok());
        assert!(FastFlagManager::apply_engine_xml_boost_profile_xml_only(
            360,
            Some(NetworkBoostProfile::CompetitiveHitReg),
        )
        .is_ok());

        let temp_root = std::env::temp_dir().join(format!(
            "test_xml_only_in_root_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_root);
        fs::create_dir_all(&temp_root).unwrap();

        let player_xml = temp_root.join("GlobalBasicSettings_13.xml");
        let studio_xml = temp_root.join("GlobalBasicSettings_13_Studio.xml");

        // When neither Player nor Studio XML exists, OxideStrap MUST NOT fabricate minimal stub XMLs
        FastFlagManager::update_global_basic_settings_in_root(240, &temp_root).unwrap();
        FastFlagManager::apply_engine_xml_boost_profile_for_target_in_root(
            360,
            Some(NetworkBoostProfile::MaxResponsiveness),
            true,
            &temp_root,
        )
        .unwrap();
        assert!(!player_xml.exists(), "Missing Player XML must NEVER be stubbed");
        assert!(!studio_xml.exists(), "Missing Studio XML must NEVER be stubbed");

        // Seed valid Player XML only -> Studio XML stays absent while Player XML updates
        let baseline = "<roblox version=\"4\"><Item class=\"UserGameSettings\"><Properties><int name=\"FramerateCap\">60</int></Properties></Item></roblox>";
        fs::write(&player_xml, baseline).unwrap();
        FastFlagManager::update_global_basic_settings_in_root(240, &temp_root).unwrap();
        assert!(player_xml.is_file());
        assert!(!studio_xml.exists());
        assert!(fs::read_to_string(&player_xml)
            .unwrap()
            .contains("<int name=\"FramerateCap\">240</int>"));

        // When Studio XML also exists, both Player and Studio XML are synchronized together
        fs::write(&studio_xml, baseline).unwrap();
        FastFlagManager::apply_engine_xml_boost_profile_in_root(
            360,
            Some(NetworkBoostProfile::MaxResponsiveness),
            &temp_root,
        )
        .unwrap();
        let p_after = fs::read_to_string(&player_xml).unwrap();
        let s_after = fs::read_to_string(&studio_xml).unwrap();
        assert!(p_after.contains("<int name=\"FramerateCap\">360</int>"));
        assert!(p_after.contains("<bool name=\"MicroProfilerWebServerEnabled\">false</bool>"));
        assert!(s_after.contains("<int name=\"FramerateCap\">360</int>"));
        assert!(s_after.contains("<bool name=\"OnScreenProfilerEnabled\">false</bool>"));

        let mod_p = fs::metadata(&player_xml).unwrap().modified().unwrap();
        let mod_s = fs::metadata(&studio_xml).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        FastFlagManager::apply_engine_xml_boost_profile_in_root(
            360,
            Some(NetworkBoostProfile::MaxResponsiveness),
            &temp_root,
        )
        .unwrap();
        assert_eq!(fs::metadata(&player_xml).unwrap().modified().unwrap(), mod_p);
        assert_eq!(fs::metadata(&studio_xml).unwrap().modified().unwrap(), mod_s);

        let _ = fs::remove_dir_all(&temp_root);
    }

    #[test]
    fn test_apply_to_version_skips_state_rewrite_when_managed_keys_unchanged() {
        struct SandboxGuard(PathBuf);
        impl Drop for SandboxGuard {
            fn drop(&mut self) {
                Paths::set_test_oxidestrap_dir(None);
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        let root = std::env::temp_dir().join(format!(
            "test_managed_keys_skip_rewrite_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let ox_dir = root.join("ox");
        let ver_dir = root.join("version-test-001");
        fs::create_dir_all(&ox_dir).unwrap();
        fs::create_dir_all(&ver_dir).unwrap();
        let _guard = SandboxGuard(root);
        Paths::set_test_oxidestrap_dir(Some(ox_dir));

        let mut cfg = AppConfig::default();
        cfg.custom_flags
            .insert("FFlagCustomAlpha".to_string(), json!("True"));
        cfg.custom_flags
            .insert("FFlagCustomBeta".to_string(), json!("False"));

        // First apply persists managed_custom_flag_keys into state.json
        FastFlagManager::apply_to_version(&ver_dir, &cfg).unwrap();
        let state_path = Paths::state_file();
        assert!(state_path.is_file());
        assert_eq!(
            crate::config::AppState::load_raw().managed_custom_flag_keys,
            vec!["FFlagCustomAlpha".to_string(), "FFlagCustomBeta".to_string()]
        );

        let state_mtime_1 = fs::metadata(&state_path).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));

        // Second apply with identical managed keys must skip rewriting state.json completely
        FastFlagManager::apply_to_version(&ver_dir, &cfg).unwrap();
        let state_mtime_2 = fs::metadata(&state_path).unwrap().modified().unwrap();
        assert_eq!(
            state_mtime_2, state_mtime_1,
            "state.json must not be rewritten when managed_custom_flag_keys is unchanged"
        );

        // Removing a managed key must purge it from ClientAppSettings.json AND update state.json
        cfg.custom_flags.remove("FFlagCustomBeta");
        FastFlagManager::apply_to_version(&ver_dir, &cfg).unwrap();
        let flags_text = fs::read_to_string(
            ver_dir.join("ClientSettings").join("ClientAppSettings.json"),
        )
        .unwrap();
        assert!(flags_text.contains("FFlagCustomAlpha"));
        assert!(!flags_text.contains("FFlagCustomBeta"));
        assert_eq!(
            crate::config::AppState::load_raw().managed_custom_flag_keys,
            vec!["FFlagCustomAlpha".to_string()]
        );
    }

    #[test]
    fn test_player_studio_diff_and_sync_parity_large_and_compact_mixed_case() {
        use crate::fastflags::catalog::{CompactFlagCatalog, FlagCategory, FlagScope, OnlineFlagItem};

        // Build >300-item catalog (triggers the >256 fast path) with mixed-case Studio/Player/Shared keys
        let mut items: Vec<OnlineFlagItem> = (0..320)
            .map(|i| OnlineFlagItem {
                name: format!("FFlagBulkCatalogEntry{:04}", i),
                category: FlagCategory::Debug,
                scope: if i % 5 == 0 {
                    FlagScope::Studio
                } else if i % 2 == 0 {
                    FlagScope::Player
                } else {
                    FlagScope::Shared
                },
                description: "Synthetic catalog flag".to_string(),
                default_val_str: "False".to_string(),
                flag_type: "Bool".to_string(),
            })
            .collect();
        items.push(OnlineFlagItem {
            name: "FFlagDockWidgetLayoutEngineV3".to_string(),
            category: FlagCategory::Debug,
            scope: FlagScope::Studio,
            description: "Studio-only dock flag without studio keyword".to_string(),
            default_val_str: "True".to_string(),
            flag_type: "Bool".to_string(),
        });
        items.push(OnlineFlagItem {
            name: "FFlagSharedRenderPathV2".to_string(),
            category: FlagCategory::Graphics,
            scope: FlagScope::Shared,
            description: "Shared render flag".to_string(),
            default_val_str: "True".to_string(),
            flag_type: "Bool".to_string(),
        });
        items.push(OnlineFlagItem {
            name: "FFlagPlayerOnlyHudV2".to_string(),
            category: FlagCategory::Debug,
            scope: FlagScope::Player,
            description: "Player flag".to_string(),
            default_val_str: "True".to_string(),
            flag_type: "Bool".to_string(),
        });

        let compact = CompactFlagCatalog::from_online_items(items.clone());

        let mut player_map = serde_json::Map::new();
        player_map.insert("FFlagSharedRenderPathV2".to_string(), json!("True"));
        player_map.insert("FFlagPlayerOnlyHudV2".to_string(), json!("True"));

        let mut studio_map = serde_json::Map::new();
        // Mixed-case match against Studio-scoped catalog entry (no "studio" substring!)
        studio_map.insert("fflagdockwidgetlayoutenginev3".to_string(), json!("True"));
        // Uppercase match against bulk Studio entry #0005
        studio_map.insert("FFLAGBULKCATALOGENTRY0005".to_string(), json!("True"));
        // Keyword-based Studio-only flag
        studio_map.insert("FFlagStudioRibbonCustomTest".to_string(), json!("True"));
        // Compatible Shared flag (different value)
        studio_map.insert("FFlagSharedRenderPathV2".to_string(), json!("False"));
        // Compatible Player-scoped bulk entry #0002
        studio_map.insert("fflagbulkcatalogentry0002".to_string(), json!("True"));
        // Deprecated graphics flag
        studio_map.insert("FFlagDebugGraphicsPreferOpenGL".to_string(), json!("True"));

        // Direct single-key parity across every key in studio_map
        for key in studio_map.keys() {
            let linear_ref = {
                let lower = key.to_ascii_lowercase();
                if FastFlagManager::is_studio_only_keyword(&lower) {
                    Some("Studio-only flag")
                } else if items
                    .iter()
                    .any(|it| it.name.eq_ignore_ascii_case(key) && it.scope == FlagScope::Studio)
                {
                    Some("Studio-scoped catalog flag")
                } else {
                    FastFlagManager::player_incompatible_reason_post_catalog(key, &lower)
                }
            };
            assert_eq!(
                FastFlagManager::player_incompatible_reason(key, Some(&items)),
                linear_ref,
                "player_incompatible_reason mismatch for {}",
                key
            );
            assert_eq!(
                FastFlagManager::player_incompatible_reason_compact(key, Some(&compact)),
                linear_ref,
                "player_incompatible_reason_compact mismatch for {}",
                key
            );
        }

        // Diff parity: unsorted slice (>256) vs CompactFlagCatalog
        let diff_slice = FastFlagManager::compute_player_studio_diff(&player_map, &studio_map, Some(&items));
        let diff_compact = FastFlagManager::compute_player_studio_diff_compact(&player_map, &studio_map, Some(&compact));

        assert_eq!(diff_slice.same_count, diff_compact.same_count);
        assert_eq!(diff_slice.different_count, diff_compact.different_count);
        assert_eq!(diff_slice.only_player_count, diff_compact.only_player_count);
        assert_eq!(diff_slice.only_studio_count, diff_compact.only_studio_count);
        assert_eq!(diff_slice.excluded_for_studio_count, diff_compact.excluded_for_studio_count);
        assert_eq!(diff_slice.excluded_for_player_count, diff_compact.excluded_for_player_count);
        assert_eq!(diff_slice.entries.len(), diff_compact.entries.len());
        for (a, b) in diff_slice.entries.iter().zip(diff_compact.entries.iter()) {
            assert_eq!(a.key, b.key);
            assert_eq!(a.status, b.status);
            assert_eq!(a.incompatible_for_studio, b.incompatible_for_studio);
            assert_eq!(a.incompatible_for_player, b.incompatible_for_player);
        }
        // 4 studio keys must be flagged incompatible for Player:
        // fflagdockwidgetlayoutenginev3, FFLAGBULKCATALOGENTRY0005, FFlagStudioRibbonCustomTest, FFlagDebugGraphicsPreferOpenGL
        assert_eq!(diff_compact.excluded_for_player_count, 4);

        // Sync parity: sync_studio_to_player_map vs sync_studio_to_player_map_compact
        let mut dst_slice = player_map.clone();
        let mut dst_compact = player_map.clone();
        let res_slice = FastFlagManager::sync_studio_to_player_map(&studio_map, &mut dst_slice, None, Some(&items));
        let res_compact = FastFlagManager::sync_studio_to_player_map_compact(&studio_map, &mut dst_compact, None, Some(&compact));
        assert_eq!(res_slice.copied_keys, res_compact.copied_keys);
        assert_eq!(res_slice.skipped_incompatible, res_compact.skipped_incompatible);
        assert_eq!(dst_slice, dst_compact);
    }

    #[test]
    fn test_apply_to_version_with_state_preloaded_and_defer_secondary_mirrors() {
        struct SandboxGuard(PathBuf);
        impl Drop for SandboxGuard {
            fn drop(&mut self) {
                Paths::set_test_oxidestrap_dir(None);
                Paths::set_test_roblox_versions_dir(None);
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        let root = std::env::temp_dir().join(format!(
            "test_apply_with_state_defer_mirrors_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let ox_dir = root.join("ox");
        let versions_dir = ox_dir.join("_test_roblox").join("Versions");
        let ver_dir = versions_dir.join("version-hot-001");
        fs::create_dir_all(&ver_dir).unwrap();
        let _guard = SandboxGuard(root);
        Paths::set_test_oxidestrap_dir(Some(ox_dir));
        Paths::set_test_roblox_versions_dir(Some(versions_dir));

        let mut cfg = AppConfig::default();
        cfg.target_fps = 240;
        cfg.custom_flags
            .insert("FFlagKeepAlpha".to_string(), json!("True"));

        // Initial apply writes target and secondary mirrors
        FastFlagManager::apply_to_version(&ver_dir, &cfg).unwrap();
        let mod_mirror = Paths::oxidestrap_mods_client_settings_file();
        assert!(mod_mirror.is_file());

        // Overwrite mirror with sentinel and verify defer_secondary_mirrors=true && !needs_write skips touching it!
        fs::write(&mod_mirror, "{\"sentinel\":true}").unwrap();
        let preloaded = AppState {
            managed_custom_flag_keys: vec!["FFlagKeepAlpha".to_string()],
            ..Default::default()
        };
        FastFlagManager::apply_to_version_with_state(&ver_dir, &cfg, Some(&preloaded), true)
            .unwrap();
        assert_eq!(
            fs::read_to_string(&mod_mirror).unwrap(),
            "{\"sentinel\":true}",
            "Hot unchanged launch with defer_secondary_mirrors=true must skip secondary mirrors"
        );

        // When config changes (needs_write=true), defer_secondary_mirrors=true STILL refreshes mirrors
        cfg.target_fps = 360;
        FastFlagManager::apply_to_version_with_state(&ver_dir, &cfg, Some(&preloaded), true)
            .unwrap();
        assert!(
            fs::read_to_string(&mod_mirror)
                .unwrap()
                .contains("\"DFIntTaskSchedulerTargetFps\": 360"),
            "Changed target flags must still update secondary mirrors"
        );

        // Removing a key listed in preloaded.managed_custom_flag_keys purges it using preloaded state directly
        cfg.custom_flags.remove("FFlagKeepAlpha");
        FastFlagManager::apply_to_version_with_state(&ver_dir, &cfg, Some(&preloaded), true)
            .unwrap();
        let target_text = fs::read_to_string(
            ver_dir.join("ClientSettings").join("ClientAppSettings.json"),
        )
        .unwrap();
        assert!(!target_text.contains("FFlagKeepAlpha"));
    }

    #[test]
    fn test_target_scoped_xml_only_touches_only_player_or_studio_xml() {
        // Public wrappers return Ok cleanly under test harness without touching host files
        assert!(FastFlagManager::update_global_basic_settings_for_target_xml_only(240, false).is_ok());
        assert!(FastFlagManager::update_global_basic_settings_for_target_xml_only(240, true).is_ok());
        assert!(FastFlagManager::apply_engine_xml_boost_profile_for_target_xml_only(
            360,
            Some(NetworkBoostProfile::CompetitiveHitReg),
            false,
        )
        .is_ok());
        assert!(FastFlagManager::apply_engine_xml_boost_profile_for_target_xml_only(
            360,
            Some(NetworkBoostProfile::CompetitiveHitReg),
            true,
        )
        .is_ok());

        let temp_root = std::env::temp_dir().join(format!(
            "test_target_scoped_xml_only_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_root);
        fs::create_dir_all(&temp_root).unwrap();

        let player_xml = temp_root.join("GlobalBasicSettings_13.xml");
        let studio_xml = temp_root.join("GlobalBasicSettings_13_Studio.xml");
        let baseline = "<roblox version=\"4\"><Item class=\"UserGameSettings\"><Properties><int name=\"FramerateCap\">60</int></Properties></Item></roblox>";
        fs::write(&player_xml, baseline).unwrap();
        fs::write(&studio_xml, baseline).unwrap();

        // Player-scoped update MUST touch ONLY GlobalBasicSettings_13.xml
        FastFlagManager::update_global_basic_settings_for_target_in_root(240, false, &temp_root)
            .unwrap();
        assert!(fs::read_to_string(&player_xml)
            .unwrap()
            .contains("<int name=\"FramerateCap\">240</int>"));
        assert!(
            fs::read_to_string(&studio_xml)
                .unwrap()
                .contains("<int name=\"FramerateCap\">60</int>"),
            "Player-scoped XML sync must NEVER modify Studio XML"
        );

        // Studio-scoped boost update MUST touch ONLY GlobalBasicSettings_13_Studio.xml
        FastFlagManager::apply_engine_xml_boost_profile_for_target_in_root(
            360,
            Some(NetworkBoostProfile::MaxResponsiveness),
            true,
            &temp_root,
        )
        .unwrap();
        assert!(fs::read_to_string(&studio_xml)
            .unwrap()
            .contains("<int name=\"FramerateCap\">360</int>"));
        assert!(fs::read_to_string(&studio_xml)
            .unwrap()
            .contains("<bool name=\"MicroProfilerWebServerEnabled\">false</bool>"));
        assert!(
            fs::read_to_string(&player_xml)
                .unwrap()
                .contains("<int name=\"FramerateCap\">240</int>"),
            "Studio-scoped XML sync must NEVER modify Player XML"
        );
        assert!(
            !fs::read_to_string(&player_xml)
                .unwrap()
                .contains("MicroProfilerWebServerEnabled"),
            "Studio-scoped XML boost must NOT touch Player XML"
        );

        let _ = fs::remove_dir_all(&temp_root);
    }

    #[test]
    fn test_get_live_flags_map_with_state_player_studio_and_zero_double_parse_crash_doctor() {
        struct SandboxGuard(PathBuf);
        impl Drop for SandboxGuard {
            fn drop(&mut self) {
                Paths::set_test_oxidestrap_dir(None);
                Paths::set_test_roblox_versions_dir(None);
                Paths::set_test_roblox_studio_dir(None);
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        let root = std::env::temp_dir().join(format!(
            "test_live_flags_map_with_state_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let ox_dir = root.join("ox");
        let versions_dir = ox_dir.join("_test_roblox").join("Versions");
        let player_dir = versions_dir.join("version-map-101");
        let studio_dir = root.join("studio_custom");
        fs::create_dir_all(player_dir.join("ClientSettings")).unwrap();
        fs::create_dir_all(studio_dir.join("ClientSettings")).unwrap();
        fs::write(player_dir.join("RobloxPlayerBeta.exe"), b"MZplayer").unwrap();
        fs::write(studio_dir.join("RobloxStudioBeta.exe"), b"MZstudio").unwrap();

        let _guard = SandboxGuard(root);
        Paths::set_test_oxidestrap_dir(Some(ox_dir));
        Paths::set_test_roblox_versions_dir(Some(versions_dir.clone()));
        Paths::set_test_roblox_studio_dir(Some(studio_dir.clone()));

        // Player disk file contains a real graphics conflict + fake community flag
        fs::write(
            player_dir.join("ClientSettings").join("ClientAppSettings.json"),
            r#"{
                "DFIntTaskSchedulerTargetFps": 240,
                "FFlagDebugGraphicsPreferVulkan": "True",
                "FFlagDebugGraphicsPreferD3D11": "True",
                "FFlagOptimizeNetwork": "True"
            }"#,
        )
        .unwrap();

        let mut cfg = AppConfig::default();
        cfg.pinned_player_version = Some("version-map-101".to_string());
        let st = AppState::default();

        let player_map = FastFlagManager::get_live_flags_map_with_state(&cfg, false, Some(&st));
        assert!(!player_map.contains_key("FFlagOptimizeNetwork"), "Fake community flag must be scrubbed");
        assert_eq!(player_map.get("FFlagDebugGraphicsPreferVulkan"), Some(&json!("True")));
        assert_eq!(player_map.get("FFlagDebugGraphicsPreferD3D11"), Some(&json!("True")));

        // Zero-double-parse CrashDoctor detects exact same critical issue from the map directly
        let issues_map =
            crate::launcher::crash_doctor::CrashDoctor::diagnose_prelaunch_critical_flags_from_map(
                &cfg,
                &player_map,
            );
        let (live_text, _) = FastFlagManager::get_live_flags_json(&cfg, None);
        let issues_text =
            crate::launcher::crash_doctor::CrashDoctor::diagnose_prelaunch_critical_flags(
                &cfg,
                Some(&live_text),
            );
        assert_eq!(issues_map, issues_text);
        assert!(!issues_map.is_empty());

        // Studio mode reads studio flags and strips Studio-breaking flags cleanly
        fs::write(
            studio_dir.join("ClientSettings").join("ClientAppSettings.json"),
            r#"{
                "DFIntTaskSchedulerTargetFps": 144,
                "FFlagHandleAltEnterFullscreenManually": "False"
            }"#,
        )
        .unwrap();
        let studio_map = FastFlagManager::get_live_flags_map_with_state(&cfg, true, Some(&st));
        assert_eq!(studio_map.get("DFIntTaskSchedulerTargetFps"), Some(&json!(144)));
        assert!(
            !studio_map.contains_key("FFlagHandleAltEnterFullscreenManually"),
            "Studio-breaking flag must be stripped in Studio map"
        );
    }

    #[test]
    fn test_xml_protection_no_stub_truncated_reject_backup_once_and_preserve_user_settings() {
        let base_dir = std::env::temp_dir().join(format!(
            "oxidestrap_xml_protection_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base_dir);
        fs::create_dir_all(&base_dir).unwrap();

        // 1. Missing GlobalBasicSettings_13.xml and GlobalBasicSettings_13_Studio.xml are NEVER created
        let player_xml = base_dir.join("GlobalBasicSettings_13.xml");
        let studio_xml = base_dir.join("GlobalBasicSettings_13_Studio.xml");
        FastFlagManager::update_global_basic_settings_at(240, &player_xml).unwrap();
        FastFlagManager::apply_engine_xml_boost_profile_at(
            240,
            Some(NetworkBoostProfile::CompetitiveHitReg),
            &studio_xml,
        )
        .unwrap();
        assert!(!player_xml.exists());
        assert!(!studio_xml.exists());

        // 2. Truncated / incomplete XML is rejected without overwrite
        let truncated = "<roblox version=\"4\"><Item class=\"UserGameSettings\"><Properties><int name=\"FramerateCap\">60";
        fs::write(&player_xml, truncated).unwrap();
        assert!(!FastFlagManager::is_complete_user_game_settings_xml(truncated));
        FastFlagManager::update_global_basic_settings_at(240, &player_xml).unwrap();
        FastFlagManager::apply_engine_xml_boost_profile_at(
            240,
            Some(NetworkBoostProfile::MaxResponsiveness),
            &player_xml,
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(&player_xml).unwrap(),
            truncated,
            "Truncated XML must NEVER be overwritten or mutated"
        );

        // 3. Real multi-property (>5) XML: creates .oxidestrap.bak ONCE, preserves GraphicsOptimizationMode
        //    when profile.is_none(), handles self-closing tag, and preserves explicit MicroProfiler=true
        let real_xml = concat!(
            "<roblox version=\"4\">\n",
            "\t<Item class=\"UserGameSettings\" referent=\"RBX0\">\n",
            "\t\t<Properties>\n",
            "\t\t\t<int name=\"FramerateCap\" />\n",
            "\t\t\t<float name=\"MouseSensitivity\">0.42</float>\n",
            "\t\t\t<float name=\"MasterVolume\">0.5</float>\n",
            "\t\t\t<token name=\"ControlMode\">1</token>\n",
            "\t\t\t<token name=\"GraphicsOptimizationMode\">2</token>\n",
            "\t\t\t<bool name=\"MicroProfilerWebServerEnabled\">true</bool>\n",
            "\t\t\t<bool name=\"Fullscreen\">true</bool>\n",
            "\t\t</Properties>\n",
            "\t</Item>\n",
            "</roblox>\n"
        );
        fs::write(&player_xml, real_xml).unwrap();
        assert!(FastFlagManager::is_complete_user_game_settings_xml(real_xml));

        // profile = None must update FramerateCap (from self-closing tag) while preserving GraphicsOptimizationMode=2
        FastFlagManager::apply_engine_xml_boost_profile_at(165, None, &player_xml).unwrap();
        let after_none = fs::read_to_string(&player_xml).unwrap();
        assert!(after_none.contains("<int name=\"FramerateCap\">165</int>"));
        assert!(after_none.contains("<token name=\"GraphicsOptimizationMode\">2</token>"));
        assert!(after_none.contains("<float name=\"MouseSensitivity\">0.42</float>"));

        // Permanent one-time .oxidestrap.bak saved with original unmodified XML
        let bak_path = base_dir.join("GlobalBasicSettings_13.xml.oxidestrap.bak");
        assert!(bak_path.is_file());
        assert_eq!(fs::read_to_string(&bak_path).unwrap(), real_xml);

        // Second mutation with active boost preserves explicit MicroProfilerWebServerEnabled=true
        // AND does NOT overwrite the original .oxidestrap.bak!
        FastFlagManager::apply_engine_xml_boost_profile_at(
            360,
            Some(NetworkBoostProfile::CompetitiveHitReg),
            &player_xml,
        )
        .unwrap();
        let after_boost = fs::read_to_string(&player_xml).unwrap();
        assert!(after_boost.contains("<int name=\"FramerateCap\">360</int>"));
        assert!(after_boost.contains("<bool name=\"MicroProfilerWebServerEnabled\">true</bool>"));
        assert!(after_boost.contains("<bool name=\"OnScreenProfilerEnabled\">false</bool>"));
        assert_eq!(
            fs::read_to_string(&bak_path).unwrap(),
            real_xml,
            ".oxidestrap.bak must remain the original unmodified pre-OxideStrap XML"
        );

        let _ = fs::remove_dir_all(&base_dir);
    }

    #[test]
    fn test_safe_mode_park_and_restore_preserves_flags_across_nested_calls() {
        let ver_dir = std::env::temp_dir().join(format!(
            "oxidestrap_safemode_park_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&ver_dir);
        let settings_dir = ver_dir.join("ClientSettings");
        fs::create_dir_all(&settings_dir).unwrap();
        let target = settings_dir.join("ClientAppSettings.json");
        let bak = settings_dir.join("ClientAppSettings.json.safemode.bak");
        let original = "{\n  \"DFIntTaskSchedulerTargetFps\": 165,\n  \"FFlagUserCustomKeep\": \"True\"\n}";
        fs::write(&target, original).unwrap();

        let cfg = AppConfig::default();
        FastFlagManager::clear_version_flags_for_safe_mode(&ver_dir, false, &cfg).unwrap();
        assert!(!target.exists());
        assert!(bak.is_file());
        assert_eq!(fs::read_to_string(&bak).unwrap(), original);

        // Nested Safe Mode call with a temporary file must NOT clobber the original .safemode.bak
        fs::write(&target, "{\"Temporary\": true}").unwrap();
        FastFlagManager::clear_version_flags_for_safe_mode(&ver_dir, false, &cfg).unwrap();
        assert!(!target.exists());
        assert_eq!(fs::read_to_string(&bak).unwrap(), original);

        // Restore brings original file back cleanly
        FastFlagManager::restore_version_flags_from_safe_mode(&ver_dir, false).unwrap();
        assert!(target.is_file());
        assert!(!bak.exists());
        assert_eq!(fs::read_to_string(&target).unwrap(), original);

        let _ = fs::remove_dir_all(&ver_dir);
    }

    #[test]
    fn test_sanitize_case_insensitive_sfflag_sfint_float_fps_and_custom_preset_preservation() {
        // 1. sanitize_flags_map handles mixed-case keys, SFFlag/SFInt, OpenGL removal, and float -5.5 rejection
        let mut flags = serde_json::Map::new();
        flags.insert("fflagdebuggraphicspreferopengl".to_string(), json!("True"));
        flags.insert("sfflagmixedcasebool".to_string(), json!("1"));
        flags.insert("SFFlagBadBool".to_string(), json!("NotABool"));
        flags.insert("sfintmixedcaseint".to_string(), json!("42"));
        flags.insert("SFIntBadFloat".to_string(), json!(3.5));
        flags.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(-5.5));
        FastFlagManager::sanitize_flags_map(&mut flags);

        assert!(
            !flags.keys().any(|k| k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferOpenGL")),
            "OpenGL flag must be removed case-insensitively instead of rewritten to False"
        );
        assert_eq!(flags.get("sfflagmixedcasebool"), Some(&json!("True")));
        assert!(!flags.contains_key("SFFlagBadBool"));
        assert_eq!(flags.get("sfintmixedcaseint"), Some(&json!(42)));
        assert!(!flags.contains_key("SFIntBadFloat"));
        assert!(
            !flags.contains_key("DFIntTaskSchedulerTargetFps"),
            "Non-integer float -5.5 must be rejected so it cannot bypass negative FPS sanitization"
        );

        // 2. append_flags_from_json returns Err on malformed non-empty existing JSON
        let bad_append = FastFlagManager::append_flags_from_json("{ broken", r#"{"FFlagA": "True"}"#);
        assert!(bad_append.is_err());

        // 3. sync_config_from_flags_map preserves custom numeric values on preset keys
        let mut custom_num_map = serde_json::Map::new();
        custom_num_map.insert("FIntFRMMaxGrassDistance".to_string(), json!(500));
        custom_num_map.insert("DFIntS2PhysicsSenderRate".to_string(), json!(120));
        custom_num_map.insert("FIntAntialiasingQuality".to_string(), json!(8));
        custom_num_map.insert("DFIntLargePacketQueueSizeCutoffMB".to_string(), json!(50));
        let mut cfg = AppConfig::default();
        FastFlagManager::sync_config_from_flags_map(&custom_num_map, &mut cfg);
        assert!(!cfg.disable_terrain_grass);
        assert_eq!(cfg.physics_send_rate, PhysicsSendRate::Default);
        assert_eq!(cfg.msaa_antialiasing, MsaaLevel::Default);
        assert!(!cfg.high_throughput_packets);
        assert_eq!(cfg.custom_flags.get("FIntFRMMaxGrassDistance"), Some(&json!(500)));
        assert_eq!(cfg.custom_flags.get("DFIntS2PhysicsSenderRate"), Some(&json!(120)));
        assert_eq!(cfg.custom_flags.get("FIntAntialiasingQuality"), Some(&json!(8)));
        assert_eq!(cfg.custom_flags.get("DFIntLargePacketQueueSizeCutoffMB"), Some(&json!(50)));

        // 4. generate_flags scrubs mixed-case shadow renderer duplicates, while sanitize_flags_map
        // resolves canonical conflicts at deploy time (leaving canonical conflicts visible to CrashDoctor)
        let mut render_cfg = AppConfig::default();
        render_cfg.rendering_api = RenderingApi::Direct3D11;
        render_cfg
            .custom_flags
            .insert("fflagdebuggraphicsprefervulkan".to_string(), json!("True"));
        render_cfg
            .custom_flags
            .insert("fflagdebuggraphicspreferd3d12".to_string(), json!("True"));
        let generated = FastFlagManager::generate_flags(&render_cfg);
        assert_eq!(generated.get("FFlagDebugGraphicsPreferD3D11"), Some(&json!("True")));
        assert_eq!(generated.get("FFlagDebugGraphicsPreferVulkan"), Some(&json!("False")));
        assert!(!generated.contains_key("fflagdebuggraphicsprefervulkan"));
        assert!(!generated.contains_key("fflagdebuggraphicspreferd3d12"));

        // 5. apply_to_studio_version filters studio_incompatible_reason on fallback
        let studio_dir = std::env::temp_dir().join(format!(
            "oxidestrap_studio_filter_fallback_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&studio_dir);
        fs::create_dir_all(&studio_dir).unwrap();
        let mut studio_cfg = AppConfig::default();
        studio_cfg.menu_style = MenuStyle::Classic2020;
        studio_cfg.classic_bubble_chat = true;
        studio_cfg.target_fps = 144;
        let out_path = FastFlagManager::apply_to_studio_version(&studio_dir, &studio_cfg).unwrap();
        let out_map: serde_json::Map<String, Value> =
            serde_json::from_str(&fs::read_to_string(&out_path).unwrap()).unwrap();
        assert_eq!(out_map.get("DFIntTaskSchedulerTargetFps"), Some(&json!(144)));
        assert!(!out_map.contains_key("FFlagEnableInGameMenuChrome"));
        assert!(!out_map.contains_key("FFlagEnableBubbleChatFromChatService"));
        assert!(!out_map.contains_key("FFlagHandleAltEnterFullscreenManually"));
        let _ = fs::remove_dir_all(&studio_dir);
    }
}

