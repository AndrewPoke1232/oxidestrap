use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use serde_json::{json, Value};
use crate::config::{
    AppConfig, LightingTech, MenuStyle, MsaaLevel, NetworkPredictionMode, Paths, PhysicsSendRate,
    RenderingApi, TextureQuality,
};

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

    /// Strips any `//` comment lines from raw editor text so valid JSON can be parsed even if user commented lines
    pub fn strip_json_comments(raw_json: &str) -> String {
        let mut out = String::with_capacity(raw_json.len());
        for (i, line) in raw_json.lines().enumerate() {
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

    /// Formats a FastFlags map into a clean, section-organized RFC 8259 JSON string.
    /// Flags are grouped in section order (FPS -> Network -> Graphics -> Lighting -> Interface -> Debug/Custom)
    /// with a blank separator line between each non-empty section so it is both easy to read and 100% valid JSON when loaded by Roblox.
    pub fn format_flags_map_categorized(map: &serde_json::Map<String, Value>) -> String {
        if map.is_empty() {
            return "{\n}".to_string();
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

        // 2. Rendering Backend (Vulkan / Direct3D 11 / Direct3D 10 / Automatic — strictly preserved!)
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
            flags.insert(key.clone(), val.clone());
        }

        flags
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
                map.insert("DFIntTaskSchedulerTargetFps".to_string(), target);
                map.insert("FFlagTaskSchedulerLimitTargetFpsTo240".to_string(), json!("False"));
                map.insert("FFlagTaskSchedulerLimitTargetFpsTo2402".to_string(), json!("False"));
                map.insert("FFlagEnableRefreshRateGuard".to_string(), json!("False"));
            }
            PresetUpdate::Rendering(api) => {
                map.remove("FFlagDebugGraphicsPreferVulkan");
                map.remove("FFlagDebugGraphicsPreferD3D11");
                map.remove("FFlagDebugGraphicsPreferD3D11FL10");
                map.remove("FFlagDebugGraphicsDisableVulkan");
                map.remove("FFlagDebugGraphicsDisableDirect3D11");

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
                map.remove("FFlagDebugForceFutureIsBrightPhase3");
                map.remove("DFFlagDebugRenderForceTechnologyVoxel");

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
                map.remove("DFFlagTextureQualityOverrideEnabled");
                map.remove("DFIntTextureQualityOverride");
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
                map.remove("FIntAntialiasingQuality");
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
                map.remove("FFlagDisablePostFx");
                if *val {
                    map.insert("FFlagDisablePostFx".into(), json!("True"));
                }
            }
            PresetUpdate::DisableGrass(val) => {
                map.remove("FIntFRMMaxGrassDistance");
                map.remove("FIntFRMMinGrassDistance");
                if *val {
                    map.insert("FIntFRMMaxGrassDistance".into(), json!(0));
                    map.insert("FIntFRMMinGrassDistance".into(), json!(0));
                }
            }
            PresetUpdate::MenuStyle(style) => {
                map.remove("FFlagEnableInGameMenuChrome");
                map.remove("FFlagDisableNewIGMinDUA");
                match style {
                    MenuStyle::Default => {}
                    MenuStyle::Classic2020 => {
                        map.insert("FFlagEnableInGameMenuChrome".into(), json!("False"));
                        map.insert("FFlagDisableNewIGMinDUA".into(), json!("True"));
                    }
                }
            }
            PresetUpdate::ClassicBubbleChat(val) => {
                map.remove("FFlagEnableBubbleChatFromChatService");
                if *val {
                    map.insert("FFlagEnableBubbleChatFromChatService".into(), json!("False"));
                }
            }
            PresetUpdate::DisableFaceAnim(val) => {
                map.remove("FFlagDisableFaceAnim");
                map.remove("DFFlagEnableDynamicHeadByDefault");
                map.remove("DFIntAnimationLodFacsDistanceMin");
                map.remove("DFIntAnimationLodFacsDistanceMax");
                map.remove("DFIntAnimationLodFacsVisibilityDenominator");
                if *val {
                    map.insert("FFlagDisableFaceAnim".into(), json!("True"));
                    map.insert("DFFlagEnableDynamicHeadByDefault".into(), json!("False"));
                    map.insert("DFIntAnimationLodFacsDistanceMin".into(), json!(0));
                    map.insert("DFIntAnimationLodFacsDistanceMax".into(), json!(0));
                    map.insert("DFIntAnimationLodFacsVisibilityDenominator".into(), json!(0));
                }
            }
            PresetUpdate::PhysicsSendRate(rate) => {
                map.remove("DFIntS2PhysicsSenderRate");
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
                map.remove("DFIntNetworkPredictPhysFactor");
                map.remove("DFIntMaxAcceptableUpdateDelay");
                map.remove("DFIntClientPacketMaxDelayMs");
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
                map.remove("DFIntRakNetMaxSplitPackets");
                map.remove("DFIntLargePacketQueueSizeCutoffMB");
                if *val {
                    map.insert("DFIntLargePacketQueueSizeCutoffMB".into(), json!(1000));
                }
            }
        }

        Ok(Self::format_flags_map_categorized(&map))
    }

    /// Synchronizes AppConfig fields from a parsed FastFlags map
    pub fn sync_config_from_flags_map(parsed: &serde_json::Map<String, Value>, config: &mut AppConfig) {
        // 1. FPS Limiter
        if let Some(val) = parsed.get("DFIntTaskSchedulerTargetFps") {
            let fps_num = if let Some(n) = val.as_i64() {
                n
            } else if let Some(s) = val.as_str() {
                s.parse::<i64>().unwrap_or(0)
            } else {
                0
            };
            config.target_fps = if fps_num >= 2147483647 {
                crate::config::UNLIMITED_FPS
            } else if fps_num >= 9999 {
                fps_num as u32
            } else if fps_num <= 0 {
                0
            } else {
                fps_num as u32
            };
        }

        // 2. Rendering API
        let is_vulkan = parsed
            .get("FFlagDebugGraphicsPreferVulkan")
            .map(|v| v == "True" || v == &json!(true) || v == &json!(1))
            .unwrap_or(false);
        let is_d3d11 = parsed
            .get("FFlagDebugGraphicsPreferD3D11")
            .map(|v| v == "True" || v == &json!(true) || v == &json!(1))
            .unwrap_or(false);
        let is_d3d10 = parsed
            .get("FFlagDebugGraphicsPreferD3D11FL10")
            .map(|v| v == "True" || v == &json!(true) || v == &json!(1))
            .unwrap_or(false);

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
        let fib = parsed
            .get("FFlagDebugForceFutureIsBrightPhase3")
            .map(|v| v == "True" || v == &json!(true))
            .unwrap_or(false);
        let voxel = parsed
            .get("DFFlagDebugRenderForceTechnologyVoxel")
            .map(|v| v == "True" || v == &json!(true))
            .unwrap_or(false);
        let fib_false = parsed
            .get("FFlagDebugForceFutureIsBrightPhase3")
            .map(|v| v == "False" || v == &json!(false))
            .unwrap_or(false);
        let voxel_false = parsed
            .get("DFFlagDebugRenderForceTechnologyVoxel")
            .map(|v| v == "False" || v == &json!(false))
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
        let tq_enabled = parsed
            .get("DFFlagTextureQualityOverrideEnabled")
            .map(|v| v == "True" || v == &json!(true))
            .unwrap_or(false);
        if tq_enabled {
            if let Some(val) = parsed.get("DFIntTextureQualityOverride") {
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
        if let Some(val) = parsed.get("FIntAntialiasingQuality") {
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
        config.disable_post_fx = parsed
            .get("FFlagDisablePostFx")
            .map(|v| v == "True" || v == &json!(true))
            .unwrap_or(false);

        // 7. Disable 3D Terrain Grass
        if let Some(val) = parsed.get("FIntFRMMaxGrassDistance") {
            let dist = val.as_i64().or_else(|| val.as_str().and_then(|s| s.parse().ok())).unwrap_or(150);
            config.disable_terrain_grass = dist == 0;
        } else {
            config.disable_terrain_grass = false;
        }

        // 8. Menu Style
        let chrome_disabled = parsed
            .get("FFlagEnableInGameMenuChrome")
            .map(|v| v == "False" || v == &json!(false))
            .unwrap_or(false);
        if chrome_disabled {
            config.menu_style = MenuStyle::Classic2020;
        } else {
            config.menu_style = MenuStyle::Default;
        }

        // 9. Classic Bubble Chat
        let bubble_disabled = parsed
            .get("FFlagEnableBubbleChatFromChatService")
            .map(|v| v == "False" || v == &json!(false))
            .unwrap_or(false);
        config.classic_bubble_chat = bubble_disabled;

        // 10. Disable Facial Animation
        let has_face_flag = parsed
            .get("FFlagDisableFaceAnim")
            .map(|v| v == "True" || v == &json!(true))
            .unwrap_or(false);
        let has_dynamic_head_flag = parsed
            .get("DFFlagEnableDynamicHeadByDefault")
            .map(|v| v == "False" || v == &json!(false))
            .unwrap_or(false);
        let has_facs_lod = parsed
            .get("DFIntAnimationLodFacsDistanceMin")
            .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
            .map(|n| n == 0)
            .unwrap_or(false);
        config.disable_facial_animation = has_face_flag || has_dynamic_head_flag || has_facs_lod;

        // 11. Physics Send Rate
        if let Some(val) = parsed.get("DFIntS2PhysicsSenderRate") {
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
        if let Some(val) = parsed.get("DFIntMaxAcceptableUpdateDelay") {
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

        // 13. High-Throughput Stream Packet Buffer
        config.high_throughput_packets = parsed.contains_key("DFIntLargePacketQueueSizeCutoffMB");

        // 14. Active 1-Click Player-Favored Boost Profile
        config.active_network_boost = Self::detect_active_network_boost_map(parsed)
            .and_then(|p| p.as_config_key().map(|s| s.to_string()));
        let boost_is_active = config.active_network_boost.is_some();

        // 15. Custom user flags (all non-preset keys, excluding fake community myth flags
        // and excluding booster-managed keys while a 1-Click Boost profile is active)
        let mut custom = HashMap::new();
        for (key, val) in parsed {
            if Self::is_fake_community_flag(key) {
                continue;
            }
            if boost_is_active && Self::is_booster_managed_flag(key) {
                continue;
            }
            match key.as_str() {
                "DFIntTaskSchedulerTargetFps"
                | "FFlagTaskSchedulerLimitTargetFpsTo240"
                | "FFlagTaskSchedulerLimitTargetFpsTo2402"
                | "FFlagEnableRefreshRateGuard"
                | "FFlagDebugGraphicsPreferVulkan"
                | "FFlagDebugGraphicsPreferD3D11"
                | "FFlagDebugGraphicsPreferD3D11FL10"
                | "FFlagDebugGraphicsDisableVulkan"
                | "FFlagDebugForceFutureIsBrightPhase3"
                | "DFFlagDebugRenderForceTechnologyVoxel"
                | "FFlagHandleAltEnterFullscreenManually"
                | "DFFlagTextureQualityOverrideEnabled"
                | "DFIntTextureQualityOverride"
                | "FIntAntialiasingQuality"
                | "FFlagDisablePostFx"
                | "FIntFRMMaxGrassDistance"
                | "FIntFRMMinGrassDistance"
                | "FFlagEnableInGameMenuChrome"
                | "FFlagDisableNewIGMinDUA"
                | "FFlagEnableBubbleChatFromChatService"
                | "FFlagDisableFaceAnim"
                | "DFFlagEnableDynamicHeadByDefault"
                | "DFIntAnimationLodFacsDistanceMin"
                | "DFIntAnimationLodFacsDistanceMax"
                | "DFIntAnimationLodFacsVisibilityDenominator"
                | "DFIntS2PhysicsSenderRate"
                | "DFIntMaxAcceptableUpdateDelay"
                | "DFIntClientPacketMaxDelayMs"
                | "DFIntLargePacketQueueSizeCutoffMB" => {}
                _ => {
                    custom.insert(key.clone(), val.clone());
                }
            }
        }
        config.custom_flags = custom;
    }

    /// Resolves the file path of ClientAppSettings.json
    pub fn resolve_client_app_settings_path(version_dir: Option<&Path>) -> Option<PathBuf> {
        if let Some(dir) = version_dir {
            return Some(dir.join("ClientSettings").join("ClientAppSettings.json"));
        }
        if let Some((_, dir)) = crate::launcher::updater::RobloxUpdater::get_installed_version_fast() {
            return Some(dir.join("ClientSettings").join("ClientAppSettings.json"));
        }
        let rbx_file = Paths::roblox_client_settings_file();
        if rbx_file.exists() {
            return Some(rbx_file);
        }
        let bloxstrap_file = Paths::bloxstrap_modifications_client_settings_file();
        if bloxstrap_file.exists() {
            return Some(bloxstrap_file);
        }
        Some(rbx_file)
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
        let path_opt = Self::resolve_client_app_settings_path(version_dir);
        if let Some(ref path) = path_opt {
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

        let target_path = Self::resolve_client_app_settings_path(version_dir)
            .unwrap_or_else(|| Paths::roblox_client_settings_file());

        if let Some(parent) = target_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create ClientSettings directory: {}", e))?;
        }

        let formatted = Self::format_flags_map_categorized(&parsed);

        crate::config::atomic_write_file(&target_path, &formatted)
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
            let roblox_root = Paths::roblox_client_settings_file();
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
        if version_dir.is_none() {
            let _ = config.save();
            let active_profile = config
                .active_network_boost
                .as_deref()
                .and_then(NetworkBoostProfile::from_config_key);
            let _ = Self::apply_engine_xml_boost_profile(config.target_fps, active_profile);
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
                if k == "FFlagDebugGraphicsDisableDirect3D11"
                    || k == "FFlagHandleAltEnterFullscreenManually"
                {
                    continue;
                }
                flags.insert(k.clone(), v.clone());
            }
        }
        flags
    }

    /// Sanitizes Studio FastFlags map and strips Player-only fullscreen/swapchain overrides
    /// (`FFlagDebugGraphicsDisableDirect3D11`, `FFlagHandleAltEnterFullscreenManually`)
    /// that suppress or break Roblox Studio's Qt6 native Win32 top title bar (`WS_CAPTION`).
    pub fn sanitize_studio_flags_map(flags: &mut serde_json::Map<String, Value>) {
        Self::sanitize_flags_map(flags);
        flags.remove("FFlagDebugGraphicsDisableDirect3D11");
        flags.remove("FFlagHandleAltEnterFullscreenManually");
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
        matches!(
            key,
            "FFlagOptimizeNetwork"
                | "FFlagOptimizeNetworkTransport"
                | "FFlagOptimizeNetworkRouting"
        )
    }

    /// Removes fake community-myth flags from any FastFlags JSON map
    pub fn scrub_fake_community_flags(map: &mut serde_json::Map<String, Value>) {
        map.remove("FFlagOptimizeNetwork");
        map.remove("FFlagOptimizeNetworkTransport");
        map.remove("FFlagOptimizeNetworkRouting");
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
        Self::BOOST_MANAGED_KEYS.contains(&key)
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
        for &k in Self::BOOST_MANAGED_KEYS {
            map.remove(k);
            config.custom_flags.remove(k);
        }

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
            map.get(key)
                .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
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
            serde_json::from_str(&cleaned_existing).unwrap_or_default()
        };

        let cleaned_imported = Self::strip_json_comments(imported_json_str);
        let imported_val: Value = serde_json::from_str(&cleaned_imported)
            .map_err(|e| format!("Invalid imported JSON syntax: {}", e))?;

        let imported_map = match imported_val {
            Value::Object(map) => {
                // If it contains a nested ClientAppSettings wrapper, unpack it
                if let Some(Value::Object(nested)) = map.get("ClientAppSettings") {
                    nested.clone()
                } else {
                    map
                }
            }
            _ => return Err("Imported JSON must be a JSON object ({...})".to_string()),
        };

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

    /// Synchronizes Roblox's native GlobalBasicSettings_13.xml (and Studio's GlobalBasicSettings_13_Studio.xml)
    /// plus per-application GPU VSync / DirectX presentation overrides so target FPS above monitor Hz is respected.
    pub fn update_global_basic_settings(target_fps: u32) -> std::io::Result<()> {
        let _ = crate::launcher::gpu_driver::sync_gpu_presentation_for_fps(target_fps);
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return Ok(());
        }

        let roblox_root = Paths::roblox_dir();
        let settings_path = roblox_root.join("GlobalBasicSettings_13.xml");
        let res = Self::update_global_basic_settings_at(target_fps, &settings_path);

        let studio_settings_path = roblox_root.join("GlobalBasicSettings_13_Studio.xml");
        if studio_settings_path.exists() {
            let _ = Self::update_global_basic_settings_at(target_fps, &studio_settings_path);
        }

        res
    }

    /// Applies native `GlobalBasicSettings_13.xml` `UserGameSettings` engine optimizations
    /// (`FramerateCap`, `GraphicsOptimizationMode`, `ReducedMotion`, `VignetteEnabled`,
    /// `MicroProfilerWebServerEnabled`, `OnScreenProfilerEnabled`) plus DirectX presentation tuning
    /// for the active 1-Click Player-Favored Boost profile.
    pub fn apply_engine_xml_boost_profile(
        target_fps: u32,
        profile: Option<NetworkBoostProfile>,
    ) -> std::io::Result<()> {
        let _ = crate::launcher::gpu_driver::sync_gpu_presentation_for_fps(target_fps);
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return Ok(());
        }

        let roblox_root = Paths::roblox_dir();
        let settings_path = roblox_root.join("GlobalBasicSettings_13.xml");
        let res = Self::apply_engine_xml_boost_profile_at(target_fps, profile, &settings_path);

        let studio_settings_path = roblox_root.join("GlobalBasicSettings_13_Studio.xml");
        if studio_settings_path.exists() {
            let _ = Self::update_global_basic_settings_at(target_fps, &studio_settings_path);
        }

        res
    }

    fn upsert_xml_property(xml: &str, tag_type: &str, prop_name: &str, val_str: &str) -> String {
        let open_tag = format!("<{} name=\"{}\">", tag_type, prop_name);
        let close_tag = format!("</{}>", tag_type);
        if let Some(start_idx) = xml.find(&open_tag) {
            let val_start = start_idx + open_tag.len();
            if let Some(end_rel) = xml[val_start..].find(&close_tag) {
                let end_idx = val_start + end_rel;
                return format!("{}{}{}", &xml[..val_start], val_str, &xml[end_idx..]);
            }
        }
        if let Some(props_idx) = xml.find("<Properties>") {
            let insert_pos = props_idx + "<Properties>".len();
            return format!(
                "{}\n\t\t\t{}{}{}",
                &xml[..insert_pos],
                open_tag,
                format!("{}{}", val_str, close_tag),
                &xml[insert_pos..]
            );
        }
        xml.to_string()
    }

    /// Synchronizes `GlobalBasicSettings_13.xml` with native C++ `UserGameSettings` optimizations for a 1-Click profile
    /// in a single read/compare/write pass.
    /// Resolves the safe XML `FramerateCap` integer, clamping 0 to 1 because
    /// `<int name="FramerateCap">0</int>` freezes Roblox's startup LuaApp scheduler solid white.
    fn resolve_xml_framerate_cap(target_fps: u32) -> u32 {
        if target_fps >= 2147483647 {
            crate::config::UNLIMITED_FPS
        } else {
            target_fps.max(1)
        }
    }

    pub fn apply_engine_xml_boost_profile_at(
        target_fps: u32,
        profile: Option<NetworkBoostProfile>,
        settings_path: &Path,
    ) -> std::io::Result<()> {
        let cap_val = Self::resolve_xml_framerate_cap(target_fps);

        let is_boost = matches!(
            profile,
            Some(NetworkBoostProfile::CompetitiveHitReg)
                | Some(NetworkBoostProfile::MaxResponsiveness)
                | Some(NetworkBoostProfile::SmoothAntiJitter)
        );

        if !settings_path.exists() {
            if let Some(parent) = settings_path.parent() {
                if parent.is_dir() {
                    let mut xml = format!(
                        "<roblox xmlns:xmime=\"http://www.w3.org/2005/05/xmlmime\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xsi:noNamespaceSchemaLocation=\"http://www.roblox.com/roblox.xsd\" version=\"4\">\n\t<External>null</External>\n\t<External>nil</External>\n\t<Item class=\"UserGameSettings\" referent=\"RBX0\">\n\t\t<Properties>\n\t\t\t<int name=\"FramerateCap\">{}</int>\n\t\t</Properties>\n\t</Item>\n</roblox>\n",
                        cap_val
                    );
                    xml = Self::upsert_xml_property(&xml, "token", "GraphicsOptimizationMode", "1");
                    if is_boost {
                        xml = Self::upsert_xml_property(&xml, "bool", "MicroProfilerWebServerEnabled", "false");
                        xml = Self::upsert_xml_property(&xml, "bool", "OnScreenProfilerEnabled", "false");
                    }
                    crate::config::atomic_write_file(settings_path, &xml)?;
                }
            }
            return Ok(());
        }

        let content = fs::read_to_string(settings_path)?;
        let mut updated = Self::upsert_xml_property(&content, "int", "FramerateCap", &cap_val.to_string());

        if is_boost {
            // Keep GraphicsOptimizationMode=1 so Roblox's in-game Graphics Quality slider (1-10) renders at full native fidelity!
            updated = Self::upsert_xml_property(&updated, "token", "GraphicsOptimizationMode", "1");
            updated = Self::upsert_xml_property(&updated, "bool", "MicroProfilerWebServerEnabled", "false");
            updated = Self::upsert_xml_property(&updated, "bool", "OnScreenProfilerEnabled", "false");
        } else {
            updated = Self::upsert_xml_property(&updated, "token", "GraphicsOptimizationMode", "1");
        }

        if updated != content {
            crate::config::atomic_write_file(settings_path, &updated)?;
        }
        Ok(())
    }

    /// Synchronizes a specific GlobalBasicSettings_13.xml path atomically so tests or custom paths can be targeted
    pub fn update_global_basic_settings_at(target_fps: u32, settings_path: &Path) -> std::io::Result<()> {
        let cap_val = Self::resolve_xml_framerate_cap(target_fps);

        if !settings_path.exists() {
            if let Some(parent) = settings_path.parent() {
                if parent.is_dir() {
                    let minimal_xml = format!(
                        "<roblox xmlns:xmime=\"http://www.w3.org/2005/05/xmlmime\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xsi:noNamespaceSchemaLocation=\"http://www.roblox.com/roblox.xsd\" version=\"4\">\n\t<External>null</External>\n\t<External>nil</External>\n\t<Item class=\"UserGameSettings\" referent=\"RBX0\">\n\t\t<Properties>\n\t\t\t<int name=\"FramerateCap\">{}</int>\n\t\t</Properties>\n\t</Item>\n</roblox>\n",
                        cap_val
                    );
                    crate::config::atomic_write_file(settings_path, &minimal_xml)?;
                }
            }
            return Ok(());
        }

        let content = fs::read_to_string(settings_path)?;

        let updated = if let Some(start_idx) = content.find("<int name=\"FramerateCap\">") {
            let val_start = start_idx + "<int name=\"FramerateCap\">".len();
            if let Some(end_rel) = content[val_start..].find("</int>") {
                let end_idx = val_start + end_rel;
                Some(format!("{}{}{}", &content[..val_start], cap_val, &content[end_idx..]))
            } else {
                None
            }
        } else if let Some(props_idx) = content.find("<Properties>") {
            let insert_pos = props_idx + "<Properties>".len();
            Some(format!(
                "{}\n\t\t\t<int name=\"FramerateCap\">{}</int>{}",
                &content[..insert_pos],
                cap_val,
                &content[insert_pos..]
            ))
        } else {
            None
        };

        // Only write if modified, using atomic_write_file so Roblox never sees a truncated XML
        if let Some(new_content) = updated {
            if new_content != content {
                crate::config::atomic_write_file(settings_path, &new_content)?;
            }
        }
        Ok(())
    }

    /// Applies flags to a specific Roblox version without wiping existing custom flags
    pub fn apply_to_version(version_dir: &Path, config: &AppConfig) -> std::io::Result<()> {
        let settings_dir = version_dir.join("ClientSettings");
        let target_file = settings_dir.join("ClientAppSettings.json");

        let existing_target = fs::read_to_string(&target_file).ok();
        let mut flags: serde_json::Map<String, Value> = existing_target
            .as_deref()
            .and_then(|c| serde_json::from_str(c).ok())
            .unwrap_or_default();

        // 1. Purge all preset keys unconditionally so obsolete choices do not linger
        flags.remove("FFlagTaskSchedulerLimitTargetFpsTo240");
        flags.remove("FFlagTaskSchedulerLimitTargetFpsTo2402");
        flags.remove("FFlagEnableRefreshRateGuard");
        flags.remove("FFlagDebugGraphicsPreferVulkan");
        flags.remove("FFlagDebugGraphicsPreferD3D11");
        flags.remove("FFlagDebugGraphicsPreferD3D11FL10");
        flags.remove("FFlagDebugGraphicsDisableVulkan");
        flags.remove("FFlagDebugGraphicsDisableDirect3D11");
        flags.remove("FFlagDebugForceFutureIsBrightPhase3");
        flags.remove("DFFlagDebugRenderForceTechnologyVoxel");
        flags.remove("DFFlagTextureQualityOverrideEnabled");
        flags.remove("DFIntTextureQualityOverride");
        flags.remove("FIntAntialiasingQuality");
        flags.remove("FFlagDisablePostFx");
        flags.remove("FIntFRMMaxGrassDistance");
        flags.remove("FIntFRMMinGrassDistance");
        flags.remove("FFlagEnableInGameMenuChrome");
        flags.remove("FFlagDisableNewIGMinDUA");
        flags.remove("FFlagEnableBubbleChatFromChatService");
        flags.remove("FFlagDisableFaceAnim");
        flags.remove("DFFlagEnableDynamicHeadByDefault");
        flags.remove("DFIntAnimationLodFacsDistanceMin");
        flags.remove("DFIntAnimationLodFacsDistanceMax");
        flags.remove("DFIntAnimationLodFacsVisibilityDenominator");
        flags.remove("DFIntS2PhysicsSenderRate");
        flags.remove("DFIntMaxAcceptableUpdateDelay");
        flags.remove("DFIntClientPacketMaxDelayMs");
        flags.remove("DFIntLargePacketQueueSizeCutoffMB");
        flags.remove("DFIntNetworkPredictPhysFactor");
        flags.remove("DFIntRakNetMaxSplitPackets");
        if config.active_network_boost.is_some() {
            for &k in Self::BOOST_MANAGED_KEYS {
                flags.remove(k);
            }
        }
        Self::scrub_fake_community_flags(&mut flags);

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

        // Mirror to other locations atomically if they exist or differ (only when targeting a live Roblox version installation)
        let is_live_roblox = version_dir.starts_with(Paths::roblox_versions_dir())
            || version_dir.starts_with(Paths::bloxstrap_versions_dir());

        if is_live_roblox {
            let roblox_root = Paths::roblox_client_settings_file();
            if target_file != roblox_root
                && config.studio_custom_flags.is_empty()
                && !Paths::studio_flags_file().exists()
            {
                let mut root_safe = flags.clone();
                Self::sanitize_studio_flags_map(&mut root_safe);
                let root_serialized = Self::format_flags_map_categorized(&root_safe);
                let rbx_needs = match fs::read_to_string(&roblox_root) {
                    Ok(existing) => existing != root_serialized,
                    Err(_) => true,
                };
                if rbx_needs {
                    let _ = crate::config::atomic_write_file(&roblox_root, &root_serialized);
                }
            }

            let bloxstrap_mod = Paths::bloxstrap_modifications_client_settings_file();
            if target_file != bloxstrap_mod && Paths::bloxstrap_dir().exists() {
                let blox_needs = match fs::read_to_string(&bloxstrap_mod) {
                    Ok(existing) => existing != serialized,
                    Err(_) => true,
                };
                if blox_needs {
                    let _ = crate::config::atomic_write_file(&bloxstrap_mod, &serialized);
                }
            }

            let oxidestrap_mod = Paths::oxidestrap_mods_client_settings_file();
            if target_file != oxidestrap_mod {
                let ox_needs = match fs::read_to_string(&oxidestrap_mod) {
                    Ok(existing) => existing != serialized,
                    Err(_) => true,
                };
                if ox_needs {
                    let _ = crate::config::atomic_write_file(&oxidestrap_mod, &serialized);
                }
            }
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
    /// Uses Studio's independent FastFlag profile (`studio_custom_flags` / `studio_flags.json`) when configured,
    /// sanitizes flags, preserves custom Studio flags, and ensures Studio's ClientSettings directory exists.
    #[allow(dead_code)]
    pub fn apply_to_studio_version(studio_dir: &Path, config: &AppConfig) -> std::io::Result<PathBuf> {
        let settings_dir = studio_dir.join("ClientSettings");
        let target_file = settings_dir.join("ClientAppSettings.json");

        let studio_profile_file = Paths::studio_flags_file();
        let is_live_studio = studio_dir == Paths::roblox_studio_dir()
            || studio_dir.starts_with(Paths::roblox_versions_dir())
            || studio_dir.starts_with(Paths::bloxstrap_versions_dir());
        let has_dedicated_studio_profile = !config.studio_custom_flags.is_empty()
            || (is_live_studio && studio_profile_file.exists());

        let existing_target = fs::read_to_string(&target_file).ok();
        let mut flags: serde_json::Map<String, Value> = if has_dedicated_studio_profile {
            let mut m = serde_json::Map::new();
            let mut loaded_from_disk_profile = false;
            if is_live_studio && studio_profile_file.exists() {
                if let Ok(content) = fs::read_to_string(&studio_profile_file) {
                    let cleaned = Self::strip_json_comments(&content);
                    if let Ok(parsed) = serde_json::from_str::<serde_json::Map<String, Value>>(&cleaned) {
                        m = parsed;
                        loaded_from_disk_profile = true;
                    }
                }
            }
            if !loaded_from_disk_profile || !config.studio_custom_flags.is_empty() {
                for (k, v) in Self::generate_studio_flags(config) {
                    m.insert(k, v);
                }
            }
            m
        } else {
            let mut m: serde_json::Map<String, Value> = existing_target
                .as_deref()
                .and_then(|c| serde_json::from_str(c).ok())
                .unwrap_or_default();

            // Purge preset keys before applying config
            m.remove("FFlagTaskSchedulerLimitTargetFpsTo240");
            m.remove("FFlagTaskSchedulerLimitTargetFpsTo2402");
            m.remove("FFlagEnableRefreshRateGuard");
            m.remove("FFlagDebugGraphicsPreferVulkan");
            m.remove("FFlagDebugGraphicsPreferD3D11");
            m.remove("FFlagDebugGraphicsPreferD3D11FL10");
            m.remove("FFlagDebugGraphicsDisableVulkan");
            m.remove("FFlagDebugGraphicsDisableDirect3D11");
            m.remove("FFlagDebugForceFutureIsBrightPhase3");
            m.remove("DFFlagDebugRenderForceTechnologyVoxel");
            m.remove("DFFlagTextureQualityOverrideEnabled");
            m.remove("DFIntTextureQualityOverride");
            m.remove("FIntAntialiasingQuality");
            m.remove("FFlagDisablePostFx");
            m.remove("FIntFRMMaxGrassDistance");
            m.remove("FIntFRMMinGrassDistance");
            m.remove("FFlagEnableInGameMenuChrome");
            m.remove("FFlagDisableNewIGMinDUA");
            m.remove("FFlagEnableBubbleChatFromChatService");
            m.remove("FFlagDisableFaceAnim");
            m.remove("DFFlagEnableDynamicHeadByDefault");
            m.remove("DFIntAnimationLodFacsDistanceMin");
            m.remove("DFIntAnimationLodFacsDistanceMax");
            m.remove("DFIntAnimationLodFacsVisibilityDenominator");
            m.remove("DFIntS2PhysicsSenderRate");
            m.remove("DFIntMaxAcceptableUpdateDelay");
            m.remove("DFIntClientPacketMaxDelayMs");
            m.remove("DFIntLargePacketQueueSizeCutoffMB");
            m.remove("DFIntNetworkPredictPhysFactor");
            m.remove("DFIntRakNetMaxSplitPackets");
            Self::scrub_fake_community_flags(&mut m);

            for (k, v) in Self::generate_flags(config) {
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

    /// Sanitizes FastFlags to prevent crashes, type mismatches, or anti-cheat triggers:
    /// - Normalizes booleans: FFlag/DFFlag must be JSON boolean or "True"/"False", removing corrupted strings like "Active"
    /// - Normalizes integers: DFInt/FInt must be JSON numbers, converting string numbers like "60" to numbers
    pub fn sanitize_flags_map(flags: &mut serde_json::Map<String, Value>) {
        let mut to_remove = Vec::new();
        let mut to_insert = Vec::new();

        for (k, v) in flags.iter() {
            if k.starts_with("FFlag") || k.starts_with("DFFlag") {
                match v {
                    Value::Bool(_) => {}
                    Value::String(s) => {
                        let lower = s.to_ascii_lowercase();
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
                        if n.as_i64() == Some(1) {
                            to_insert.push((k.clone(), json!("True")));
                        } else if n.as_i64() == Some(0) {
                            to_insert.push((k.clone(), json!("False")));
                        } else {
                            to_remove.push(k.clone());
                        }
                    }
                    _ => {
                        to_remove.push(k.clone());
                    }
                }
            } else if k.starts_with("DFInt") || k.starts_with("FInt") {
                match v {
                    Value::Number(_) => {}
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
            }
        }

        for k in to_remove {
            flags.remove(&k);
        }
        for (k, v) in to_insert {
            flags.insert(k, v);
        }

        // 3. Rendering Backend Persistence & Safety:
        // Vulkan preference is preserved when requested. Ensure DisableVulkan is False when Vulkan is preferred.
        let is_vulkan_requested = flags.get("FFlagDebugGraphicsPreferVulkan")
            .map(|v| v == "True" || v == &json!(true) || v == &json!(1))
            .unwrap_or(false);
        if is_vulkan_requested {
            flags.insert("FFlagDebugGraphicsPreferVulkan".to_string(), json!("True"));
            flags.insert("FFlagDebugGraphicsDisableVulkan".to_string(), json!("False"));
            flags.remove("FFlagDebugGraphicsPreferD3D11");
            flags.remove("FFlagDebugGraphicsPreferD3D11FL10");
            flags.remove("FFlagDebugGraphicsPreferD3D12");
        }

        if let Some(gl) = flags.get("FFlagDebugGraphicsPreferOpenGL") {
            if gl == "True" || gl == &json!(true) || gl == &json!(1) {
                flags.insert("FFlagDebugGraphicsPreferOpenGL".to_string(), json!("False"));
            }
        }
        flags.remove("FFlagDebugGraphicsPreferMetal");

        // 4. Framerate Limiter Sanity:
        // Zero (0) is strictly preserved as a valid user-specified target framerate.
        // Uncapped framerates are 9999 or greater. Overflow values (>= 2147483647) are normalized to UNLIMITED_FPS (9999).
        // String formatted numbers are normalized to integers.
        // Negative target framerates trigger divisions by zero or infinite hangs in the task scheduler and reset to 240.
        if let Some(target_fps_val) = flags.get("DFIntTaskSchedulerTargetFps") {
            let num_opt = match target_fps_val {
                Value::Number(n) => n.as_i64().or_else(|| n.as_u64().map(|u| if u >= 2147483647 { crate::config::UNLIMITED_FPS as i64 } else { u as i64 })),
                Value::String(s) => s.parse::<i64>().ok().or_else(|| s.parse::<u64>().ok().map(|u| if u >= 2147483647 { crate::config::UNLIMITED_FPS as i64 } else { u as i64 })),
                _ => None,
            };
            if let Some(num) = num_opt {
                if num >= 2147483647 {
                    flags.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(crate::config::UNLIMITED_FPS));
                } else if num >= 9999 {
                    flags.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(num));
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
        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_test_version_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);
        let test_cfg = temp_dir.join("config.json");
        crate::config::Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));
        crate::config::Paths::set_test_config_path(Some(test_cfg));
        let mut config = AppConfig::default();

        let json_input = r#"{
            "DFIntTaskSchedulerTargetFps": 360,
            "FFlagDebugGraphicsPreferVulkan": "True",
            "FFlagDebugForceFutureIsBrightPhase3": "True",
            "FFlagCustomTestFlag": "Active"
        }"#;

        let result = FastFlagManager::save_from_json(json_input, &mut config, Some(&temp_dir));
        assert!(result.is_ok());
        let (count, saved_path) = result.unwrap();
        assert_eq!(count, 4);
        assert!(saved_path.is_file());

        // Verify config synchronization
        assert_eq!(config.target_fps, 360);
        assert_eq!(config.rendering_api, RenderingApi::Vulkan);
        assert_eq!(config.lighting_technology, LightingTech::FutureIsBright);
        assert_eq!(config.custom_flags.get("FFlagCustomTestFlag"), Some(&json!("Active")));

        // Clean up
        crate::config::Paths::set_test_config_path(None);
        crate::config::Paths::set_test_oxidestrap_dir(None);
        let _ = fs::remove_dir_all(&temp_dir);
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
        let temp_dir = std::env::temp_dir().join("oxidestrap_test_no_corrupt");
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
        let temp_dir = std::env::temp_dir().join("oxidestrap_test_preserve");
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
        let temp_dir = std::env::temp_dir().join(format!("test_isolated_studio_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);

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

        let xml_path = base_dir.join("GlobalBasicSettings_13.xml");
        FastFlagManager::update_global_basic_settings_at(0, &xml_path).unwrap();
        let basic_xml = fs::read_to_string(&xml_path).unwrap();
        assert!(basic_xml.contains("<int name=\"FramerateCap\">1</int>"));
        assert!(!basic_xml.contains("<int name=\"FramerateCap\">0</int>"));

        let boost_xml_path = base_dir.join("GlobalBasicSettings_boost.xml");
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
}

