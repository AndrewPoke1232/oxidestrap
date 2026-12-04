use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use serde_json::{json, Value};
use rayon::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FlagScope {
    Player,
    Studio,
    Shared,
}

impl FlagScope {
    pub fn as_str(&self) -> &'static str {
        match self {
            FlagScope::Player => "Player",
            FlagScope::Studio => "Studio",
            FlagScope::Shared => "Shared",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FlagCategory {
    Performance,
    Graphics,
    Lighting,
    Network,
    Audio,
    Debug,
    Controls,
}

impl FlagCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            FlagCategory::Performance => "Performance",
            FlagCategory::Graphics => "Graphics",
            FlagCategory::Lighting => "Lighting",
            FlagCategory::Network => "Network",
            FlagCategory::Audio => "Audio",
            FlagCategory::Debug => "Debug",
            FlagCategory::Controls => "Controls",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AllowlistStatus {
    EngineXmlBacked,
    HonoredLocal,
    MayBeDroppedByAllowlist,
    UnknownCustom,
}

impl AllowlistStatus {
    #[allow(dead_code)]
    pub fn label(&self) -> &'static str {
        match self {
            AllowlistStatus::EngineXmlBacked => "XML / GPU Backed (Always Active)",
            AllowlistStatus::HonoredLocal => "Locally Honored / Studio",
            AllowlistStatus::MayBeDroppedByAllowlist => "Likely Dropped by Hyperion Allowlist",
            AllowlistStatus::UnknownCustom => "Custom / Unverified Flag",
        }
    }
}

#[derive(Debug, Clone)]
pub struct CatalogFlag {
    pub name: &'static str,
    pub category: FlagCategory,
    pub description: &'static str,
    pub default_val_str: &'static str,
    pub flag_type: &'static str,
}

impl CatalogFlag {
    #[allow(dead_code)]
    pub fn parsed_default(&self) -> Value {
        serde_json::from_str(self.default_val_str).unwrap_or(json!(self.default_val_str))
    }
}

#[inline]
fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    crate::launcher::cpu_features::contains_ignore_ascii_case(haystack, needle)
}

#[inline]
fn starts_with_ignore_ascii_case(haystack: &str, prefix: &str) -> bool {
    crate::launcher::cpu_features::starts_with_ignore_ascii_case(haystack, prefix)
}

fn infer_flag_type(name: &str, val: &str) -> &'static str {
    if starts_with_ignore_ascii_case(name, "FFlag")
        || starts_with_ignore_ascii_case(name, "DFFlag")
        || starts_with_ignore_ascii_case(name, "SFFlag")
    {
        "Bool"
    } else if starts_with_ignore_ascii_case(name, "FInt")
        || starts_with_ignore_ascii_case(name, "DFInt")
        || starts_with_ignore_ascii_case(name, "SFInt")
    {
        "Int"
    } else if starts_with_ignore_ascii_case(name, "FString")
        || starts_with_ignore_ascii_case(name, "DFString")
        || starts_with_ignore_ascii_case(name, "SFString")
    {
        "String"
    } else if starts_with_ignore_ascii_case(name, "FLog")
        || starts_with_ignore_ascii_case(name, "DFLog")
    {
        "Log"
    } else if val.eq_ignore_ascii_case("true") || val.eq_ignore_ascii_case("false") {
        "Bool"
    } else if val.parse::<i64>().is_ok() {
        "Int"
    } else {
        "String"
    }
}

fn infer_category(name: &str) -> FlagCategory {
    if contains_ignore_ascii_case(name, "audio")
        || contains_ignore_ascii_case(name, "sound")
        || contains_ignore_ascii_case(name, "voice")
        || contains_ignore_ascii_case(name, "speaker")
        || contains_ignore_ascii_case(name, "mic")
        || contains_ignore_ascii_case(name, "fmod")
        || contains_ignore_ascii_case(name, "dsp")
    {
        return FlagCategory::Audio;
    }

    if contains_ignore_ascii_case(name, "lighting")
        || contains_ignore_ascii_case(name, "shadow")
        || contains_ignore_ascii_case(name, "bloom")
        || contains_ignore_ascii_case(name, "futureisbright")
        || contains_ignore_ascii_case(name, "voxel")
        || contains_ignore_ascii_case(name, "ssao")
        || contains_ignore_ascii_case(name, "sunray")
        || contains_ignore_ascii_case(name, "volumetric")
        || contains_ignore_ascii_case(name, "cloud")
    {
        return FlagCategory::Lighting;
    }

    if contains_ignore_ascii_case(name, "camera")
        || contains_ignore_ascii_case(name, "mouse")
        || contains_ignore_ascii_case(name, "keyboard")
        || contains_ignore_ascii_case(name, "touch")
        || contains_ignore_ascii_case(name, "gamepad")
        || contains_ignore_ascii_case(name, "freecam")
        || contains_ignore_ascii_case(name, "clicktomove")
        || contains_ignore_ascii_case(name, "thumbstick")
        || contains_ignore_ascii_case(name, "cursor")
    {
        return FlagCategory::Controls;
    }

    if contains_ignore_ascii_case(name, "fps")
        || contains_ignore_ascii_case(name, "framerate")
        || contains_ignore_ascii_case(name, "taskscheduler")
        || contains_ignore_ascii_case(name, "perf")
        || contains_ignore_ascii_case(name, "memory")
        || contains_ignore_ascii_case(name, "cache")
        || contains_ignore_ascii_case(name, "throttle")
        || contains_ignore_ascii_case(name, "pool")
        || contains_ignore_ascii_case(name, "preload")
    {
        return FlagCategory::Performance;
    }

    if contains_ignore_ascii_case(name, "graphics")
        || contains_ignore_ascii_case(name, "render")
        || contains_ignore_ascii_case(name, "texture")
        || contains_ignore_ascii_case(name, "d3d")
        || contains_ignore_ascii_case(name, "vulkan")
        || contains_ignore_ascii_case(name, "opengl")
        || contains_ignore_ascii_case(name, "metal")
        || contains_ignore_ascii_case(name, "shader")
        || contains_ignore_ascii_case(name, "postfx")
        || contains_ignore_ascii_case(name, "antialiasing")
        || contains_ignore_ascii_case(name, "msaa")
        || contains_ignore_ascii_case(name, "mesh")
        || contains_ignore_ascii_case(name, "terrain")
        || contains_ignore_ascii_case(name, "resolution")
    {
        return FlagCategory::Graphics;
    }

    if contains_ignore_ascii_case(name, "network")
        || contains_ignore_ascii_case(name, "packet")
        || contains_ignore_ascii_case(name, "ping")
        || contains_ignore_ascii_case(name, "raknet")
        || contains_ignore_ascii_case(name, "physics")
        || contains_ignore_ascii_case(name, "replication")
        || contains_ignore_ascii_case(name, "replicator")
        || contains_ignore_ascii_case(name, "http")
        || contains_ignore_ascii_case(name, "teleport")
        || contains_ignore_ascii_case(name, "bandwidth")
    {
        return FlagCategory::Network;
    }

    FlagCategory::Debug
}

pub struct FlagCatalog;


#[allow(dead_code)]
impl FlagCatalog {
    pub const ALL_FLAGS: &'static [CatalogFlag] = &[
        // === Performance & Frame Rate ===
        CatalogFlag {
            name: "DFIntTaskSchedulerTargetFps",
            category: FlagCategory::Performance,
            description: "Custom FPS limit target (0=0 FPS, 60, 144, 240, 9999=Uncapped)",
            default_val_str: "0",
            flag_type: "Int",
        },
        CatalogFlag {
            name: "FFlagTaskSchedulerLimitTargetFpsTo240",
            category: FlagCategory::Performance,
            description: "Disables internal 240 FPS clamping in Roblox engine",
            default_val_str: "\"False\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagDebugDisplayFPS",
            category: FlagCategory::Performance,
            description: "Displays built-in real-time FPS counter overlay",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagDisablePostFx",
            category: FlagCategory::Performance,
            description: "Disables post-processing shaders for maximum FPS & lower latency",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "DFFlagDisableDPIScale",
            category: FlagCategory::Performance,
            description: "Prevents high-DPI window resizing stutter and input lag",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagFastGPULightBaking",
            category: FlagCategory::Performance,
            description: "Accelerates dynamic scene light baking using modern GPU pipelines",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "DFFlagDebugPerfMode",
            category: FlagCategory::Performance,
            description: "Enables ultra-low-latency performance rendering profile",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagPreloadAllFonts",
            category: FlagCategory::Performance,
            description: "Preloads UI fonts during startup to eliminate text render hitching",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagEnableQuickGameLaunch",
            category: FlagCategory::Performance,
            description: "Accelerates place loading by bypassing redundant initial handshakes",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "DFIntMaximumFreeMemoryAtStartup",
            category: FlagCategory::Performance,
            description: "Allocates startup memory headroom (MB) to prevent garbage spikes",
            default_val_str: "1024",
            flag_type: "Int",
        },
        CatalogFlag {
            name: "FIntTargetRefreshesPerSecond",
            category: FlagCategory::Performance,
            description: "Engine internal task scheduler refresh rate frequency",
            default_val_str: "144",
            flag_type: "Int",
        },
        CatalogFlag {
            name: "FFlagRenderNoLowFrmDrop",
            category: FlagCategory::Performance,
            description: "Prevents automatic resolution and frame dropping during sudden drops",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagFastTextureStreaming",
            category: FlagCategory::Performance,
            description: "Accelerates async disk-to-VRAM texture streaming pipeline",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagFastTrackMeshDeform",
            category: FlagCategory::Performance,
            description: "Multi-threaded SIMD acceleration for character mesh deformation",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "DFIntTexturePoolSizeMB",
            category: FlagCategory::Performance,
            description: "Dedicated VRAM texture cache pool allocation in megabytes",
            default_val_str: "1024",
            flag_type: "Int",
        },
        CatalogFlag {
            name: "FFlagDebugDisableTelemetry",
            category: FlagCategory::Performance,
            description: "Disables background metrics telemetry network dispatch",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagDebugDisableCrashReport",
            category: FlagCategory::Performance,
            description: "Disables crash reporting upload overhead on process termination",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },

        // === Graphics & Rendering APIs ===
        CatalogFlag {
            name: "FFlagDebugGraphicsPreferD3D11",
            category: FlagCategory::Graphics,
            description: "Forces Direct3D 11 rendering backend",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagDebugGraphicsPreferVulkan",
            category: FlagCategory::Graphics,
            description: "Forces Vulkan rendering backend for lower CPU driver overhead",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagDebugGraphicsPreferOpenGL",
            category: FlagCategory::Graphics,
            description: "Forces legacy OpenGL rendering backend",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagDebugGraphicsDisableVulkan",
            category: FlagCategory::Graphics,
            description: "Explicitly prevents Vulkan initialization",
            default_val_str: "\"False\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagDebugGraphicsPreferD3D11FL10",
            category: FlagCategory::Graphics,
            description: "Forces Direct3D 11 Feature Level 10 for legacy GPUs",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagDebugGraphicsPreferD3D11FL11",
            category: FlagCategory::Graphics,
            description: "Forces Direct3D 11 Feature Level 11",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "DFFlagTextureQualityOverrideEnabled",
            category: FlagCategory::Graphics,
            description: "Enables manual texture resolution scaling override",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "DFIntTextureQualityOverride",
            category: FlagCategory::Graphics,
            description: "Texture resolution tier (1=Low, 2=Medium, 3=Ultra High)",
            default_val_str: "3",
            flag_type: "Int",
        },
        CatalogFlag {
            name: "FFlagFixGraphicsQuality",
            category: FlagCategory::Graphics,
            description: "Fixes automatic graphics slider level clamping in-game",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FIntAntialiasingQuality",
            category: FlagCategory::Graphics,
            description: "MSAA hardware anti-aliasing level (0=Off, 2=2x, 4=4x)",
            default_val_str: "0",
            flag_type: "Int",
        },
        CatalogFlag {
            name: "FIntFRMMaxGrassDistance",
            category: FlagCategory::Graphics,
            description: "Maximum draw distance for procedural terrain grass (0-500)",
            default_val_str: "150",
            flag_type: "Int",
        },
        CatalogFlag {
            name: "FIntFRMMinGrassDistance",
            category: FlagCategory::Graphics,
            description: "Minimum draw distance for procedural terrain grass (0-500)",
            default_val_str: "10",
            flag_type: "Int",
        },
        CatalogFlag {
            name: "FFlagDisableFaceAnim",
            category: FlagCategory::Graphics,
            description: "Disables dynamic heads & avatar facial animation rigging",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FIntTerrainArraySliceSize",
            category: FlagCategory::Graphics,
            description: "Size of terrain chunk array slices in memory",
            default_val_str: "8",
            flag_type: "Int",
        },
        CatalogFlag {
            name: "FFlagHandleAltEnterFullscreenManually",
            category: FlagCategory::Graphics,
            description: "Optimizes Alt+Enter borderless fullscreen transitions",
            default_val_str: "\"False\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "DFIntMaxFrameBufferSize",
            category: FlagCategory::Graphics,
            description: "Maximum backbuffer swapchain frames (1=Low Latency, 2=Double, 3=Triple)",
            default_val_str: "1",
            flag_type: "Int",
        },

        // === Lighting & Shaders ===
        CatalogFlag {
            name: "FFlagDisableBloom",
            category: FlagCategory::Lighting,
            description: "Disables bloom shader passes for cleaner visual clarity",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FIntRenderShadowIntensity",
            category: FlagCategory::Lighting,
            description: "Dynamic shadow opacity (0=completely disables shadow rendering)",
            default_val_str: "0",
            flag_type: "Int",
        },
        CatalogFlag {
            name: "DFFlagDebugRenderForceTechnologyVoxel",
            category: FlagCategory::Lighting,
            description: "Forces Legacy Voxel (Phase 1) lighting for maximum performance",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagDebugForceFutureIsBrightPhase2",
            category: FlagCategory::Lighting,
            description: "Forces ShadowMap (Phase 2) lighting technology",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagDebugForceFutureIsBrightPhase3",
            category: FlagCategory::Lighting,
            description: "Forces Future is Bright (Phase 3) cinematic lighting",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagDebugSkyGray",
            category: FlagCategory::Lighting,
            description: "Renders solid sky to dramatically decrease rasterization load",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FIntFRMMaxShadowDistance",
            category: FlagCategory::Lighting,
            description: "Maximum distance dynamic shadows are drawn from camera",
            default_val_str: "200",
            flag_type: "Int",
        },
        CatalogFlag {
            name: "FIntFRMMaxLightingDistance",
            category: FlagCategory::Lighting,
            description: "Maximum radius dynamic point and surface lights are computed",
            default_val_str: "250",
            flag_type: "Int",
        },
        CatalogFlag {
            name: "FFlagDebugDisableSSAO",
            category: FlagCategory::Lighting,
            description: "Disables Screen Space Ambient Occlusion passes",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagDebugDisableSunRays",
            category: FlagCategory::Lighting,
            description: "Disables atmospheric sun ray godrays",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagDebugDisableVolumetricFog",
            category: FlagCategory::Lighting,
            description: "Disables volumetric depth fog rendering",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagDebugDisableWaterReflections",
            category: FlagCategory::Lighting,
            description: "Disables real-time water surface planar reflections",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagDebugDisableMotionBlur",
            category: FlagCategory::Lighting,
            description: "Disables camera angular motion blur shaders",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagDebugDisableClouds",
            category: FlagCategory::Lighting,
            description: "Disables volumetric 3D cloud simulation",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagDebugDisableShadowCascades",
            category: FlagCategory::Lighting,
            description: "Disables shadow cascading calculations",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },

        // === Network & Physics ===
        CatalogFlag {
            name: "DFIntClientPacketLag",
            category: FlagCategory::Network,
            description: "Debug millisecond ping lag injection (0=normal)",
            default_val_str: "0",
            flag_type: "Int",
        },
        CatalogFlag {
            name: "DFIntClientPacketLagPercentage",
            category: FlagCategory::Network,
            description: "Percentage of network packets delayed by lag injector",
            default_val_str: "0",
            flag_type: "Int",
        },
        CatalogFlag {
            name: "DFIntHttpRbxApiMaxRetry",
            category: FlagCategory::Network,
            description: "Max HTTP retry attempts for cloud asset requests",
            default_val_str: "3",
            flag_type: "Int",
        },
        CatalogFlag {
            name: "DFIntLargePacketQueueSizeCutoffMB",
            category: FlagCategory::Network,
            description: "Maximum replication stream packet queue cutoff in MB during heavy asset bursts",
            default_val_str: "1000",
            flag_type: "Int",
        },
        CatalogFlag {
            name: "DFIntConnectionMTUSize",
            category: FlagCategory::Network,
            description: "RakNet UDP connection MTU payload size in bytes (1396 avoids PPPoE/Ethernet fragmentation)",
            default_val_str: "1396",
            flag_type: "Int",
        },
        CatalogFlag {
            name: "DFIntWaitOnRecvFromLoopEndedMS",
            category: FlagCategory::Network,
            description: "RakNet UDP recvfrom socket loop wait interval in milliseconds",
            default_val_str: "10",
            flag_type: "Int",
        },
        CatalogFlag {
            name: "DFIntMaxPhysicsTimeStepHz",
            category: FlagCategory::Network,
            description: "Physics simulation maximum rate limit in Hertz",
            default_val_str: "240",
            flag_type: "Int",
        },
        CatalogFlag {
            name: "DFIntS2PhysicsSenderRate",
            category: FlagCategory::Network,
            description: "Server-to-client physics replication send rate in Hz (30 or 60)",
            default_val_str: "60",
            flag_type: "Int",
        },
        CatalogFlag {
            name: "DFIntMaxAcceptableUpdateDelay",
            category: FlagCategory::Network,
            description: "Replication state update delay threshold (1=Ultra-Low Latency, 8=Anti-Jitter Smoothing)",
            default_val_str: "1",
            flag_type: "Int",
        },

        // === Audio & Voice ===
        CatalogFlag {
            name: "FFlagEnableSpatialAudio",
            category: FlagCategory::Audio,
            description: "Enables 3D spatial HRTF headphone audio positioning",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagVoiceChatMuteIndicator",
            category: FlagCategory::Audio,
            description: "Shows voice chat microphone state directly in game UI",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagEnableAudioPitchShift",
            category: FlagCategory::Audio,
            description: "Enables pitch shifting audio effects in experiences",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "DFFlagEnableAudioReverb",
            category: FlagCategory::Audio,
            description: "Enables dynamic room acoustics and environmental reverb",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagDebugDisableAudioDSP",
            category: FlagCategory::Audio,
            description: "Disables software DSP post-effects for audio latency reduction",
            default_val_str: "\"False\"",
            flag_type: "Bool",
        },

        // === Controls & Camera ===
        CatalogFlag {
            name: "FFlagUserModernFreecam",
            category: FlagCategory::Controls,
            description: "Enables modern cinematic freecam keyboard navigation",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagUserCameraToggle",
            category: FlagCategory::Controls,
            description: "Enables keyboard shortcut toggle for mouse pointer lock",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagUserHideCameraControl",
            category: FlagCategory::Controls,
            description: "Hides touchscreen camera controls on PC platforms",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagEnableSmoothMouse",
            category: FlagCategory::Controls,
            description: "Enables high-polling hardware smoothed mouse input",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },

        // === Debug & UI ===
        CatalogFlag {
            name: "FFlagEnableInGameMenuChrome",
            category: FlagCategory::Debug,
            description: "Modern top navigation bar UI (Chrome navigation bar)",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagEnableInGameMenuModernUI",
            category: FlagCategory::Debug,
            description: "Modern escape menu experience interface",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagDisableNewIGMinDUA",
            category: FlagCategory::Debug,
            description: "Disables modern Experience Controls escape menu in favor of classic 2020 menu",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagEnableBubbleChatFromChatService",
            category: FlagCategory::Debug,
            description: "Enables modern TextChatService bubble chat (False = classic 2015-2020 bubble chat)",
            default_val_str: "\"False\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagDebugDisplayUntrackedMemory",
            category: FlagCategory::Debug,
            description: "Displays untracked engine memory statistics in F3 debug HUD",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "FFlagGlobalWindActive",
            category: FlagCategory::Debug,
            description: "Enables dynamic global wind simulation across particles",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "DFIntCanHideGuiGroupId",
            category: FlagCategory::Debug,
            description: "Roblox Group ID authorized to toggle UI visibility (Ctrl+Shift+G)",
            default_val_str: "0",
            flag_type: "Int",
        },
    ];

    pub const CDN_URL: &'static str = "https://clientsettingscdn.roblox.com/v1/settings/application?applicationName=PCDesktopClient";
    pub const CACHE_FILE_NAME: &'static str = "fastflags_catalog_cache.json";

    pub fn cache_path() -> PathBuf {
        crate::config::Paths::oxidestrap_dir().join(Self::CACHE_FILE_NAME)
    }

    pub fn default_local_cache_path() -> PathBuf {
        if cfg!(test) || crate::launcher::gpu_driver::is_test_harness_active() {
            return Self::cache_path();
        }
        crate::config::Paths::local_app_data().join("OxideStrap").join(Self::CACHE_FILE_NAME)
    }

    pub fn all_catalog_flags() -> &'static [CatalogFlag] {
        Self::ALL_FLAGS
    }

    pub fn fetch_from_cdn() -> Result<HashMap<String, String>, String> {
        DynamicFlagAggregator::fetch_endpoint(Self::CDN_URL)
    }

    pub fn load_cache_from_path(path: &Path) -> Result<HashMap<String, String>, String> {
        let items = OnlineFlagCatalog::load_cache_from_path(path)?;
        let mut map = HashMap::with_capacity(items.len());
        for item in items {
            map.insert(item.name, item.default_val_str);
        }
        Ok(map)
    }

    pub fn save_cache_to_path(map: &HashMap<String, String>, path: &Path) -> Result<(), String> {
        let items = DynamicFlagAggregator::build_catalog_items_from_flat_map(map);
        let now_utc = chrono::Utc::now().to_rfc3339();
        let cache = FastFlagCatalogCache {
            version: 2,
            last_synced_utc: now_utc,
            total_count: items.len(),
            sources: vec!["LegacyMap".to_string()],
            flags: items,
        };
        OnlineFlagCatalog::save_cache_to_path(&cache, path)
    }

    pub fn load_cache() -> Result<usize, String> {
        let items = OnlineFlagCatalog::load_cache_from_path(&Self::cache_path())?;
        Ok(items.len())
    }

    pub fn sync_catalog() -> usize {
        match OnlineFlagCatalog::fetch_and_cache() {
            Ok(items) => items.len(),
            Err(_) => {
                if let Some(cached) = OnlineFlagCatalog::load_cached() {
                    cached.len()
                } else {
                    Self::ALL_FLAGS.len()
                }
            }
        }
    }

    pub fn sync_catalog_background() {
        std::thread::Builder::new()
            .name("catalog_sync".into())
            .spawn(|| {
                let _ = Self::sync_catalog();
            })
            .ok();
    }

    pub fn build_catalog_from_map(_map: &HashMap<String, String>) -> &'static [CatalogFlag] {
        Self::ALL_FLAGS
    }

    pub fn is_boolean_flag(name: &str) -> bool {
        starts_with_ignore_ascii_case(name, "FFlag")
            || starts_with_ignore_ascii_case(name, "DFFlag")
            || starts_with_ignore_ascii_case(name, "SFFlag")
            || Self::all_catalog_flags().iter().any(|f| f.name == name && f.flag_type.eq_ignore_ascii_case("bool"))
    }

    /// Classifies how a FastFlag behaves under modern Roblox Player Hyperion allowlist enforcement.
    /// Graphics/Debug/Lighting/FPS keys tracked in `GlobalBasicSettings_13.xml` or NVAPI remain active locally,
    /// whereas gameplay, physics, network, and replication DFFlags/FInts are frequently dropped by Player clients.
    pub fn classify_allowlist_status(name: &str) -> AllowlistStatus {
        let lower = name.to_ascii_lowercase();
        if lower == "dfinttaskschedulertargetfps"
            || lower.starts_with("fflagtaskschedulerlimittargetfps")
            || lower == "fflagenablerefreshrateguard"
            || lower == "fintrendertexturequalityoverride"
            || lower == "fflagdebuggraphicsdisablevulkan"
            || lower == "fflagdebuggraphicspreferd3d11"
            || lower == "fflagdebuggraphicspreferd3d11fl10"
            || lower == "fflagdebuggraphicsprefervulkan"
        {
            return AllowlistStatus::EngineXmlBacked;
        }

        if lower.starts_with("fflagdebug")
            || lower.starts_with("dfflagdebugrender")
            || lower.starts_with("dfintdebugfrm")
            || lower == "fflagdisablepostfx"
            || lower == "fflagrendershadowmapbias"
            || lower == "fintrendershadowintensity"
            || lower == "fflagusernewcameracontrolsenabled"
            || lower == "fflagchattranslationenabled"
            || lower.contains("msaa")
            || lower.contains("texturequality")
            || lower.contains("grass")
            || lower.contains("bubblechat")
            || lower.contains("facialanimation")
            || lower.contains("render")
        {
            return AllowlistStatus::HonoredLocal;
        }

        if lower.starts_with("dfintphysics")
            || lower.starts_with("dfflagphysics")
            || lower.starts_with("dfflagsim")
            || lower.starts_with("dfintconnection")
            || lower.starts_with("fintraknet")
            || lower.starts_with("dfintnetwork")
            || lower.starts_with("fflagnetwork")
            || lower.starts_with("dfintreplication")
            || lower.starts_with("fintinterpol")
            || lower.starts_with("sfint")
            || lower.starts_with("sfflag")
        {
            return AllowlistStatus::MayBeDroppedByAllowlist;
        }

        if Self::ALL_FLAGS.iter().any(|f| f.name.eq_ignore_ascii_case(name)) {
            AllowlistStatus::HonoredLocal
        } else {
            AllowlistStatus::UnknownCustom
        }
    }

    /// Matches query string against curated flags by name, category, or description
    pub fn search(query: &str) -> Vec<&'static CatalogFlag> {
        let q = query.trim();
        let flags = Self::all_catalog_flags();
        if q.is_empty() {
            return flags.iter().collect();
        }

        flags
            .par_iter()
            .filter(|f| {
                contains_ignore_ascii_case(f.name, q)
                    || contains_ignore_ascii_case(f.description, q)
                    || contains_ignore_ascii_case(f.category.as_str(), q)
            })
            .collect()
    }

    /// Autocompletion matches for a prefix currently being typed
    pub fn autocomplete_prefix(prefix: &str, limit: usize) -> Vec<&'static CatalogFlag> {
        let p = prefix.trim();
        if p.is_empty() || limit == 0 {
            return Vec::new();
        }

        let flags = Self::all_catalog_flags();
        let mut matches: Vec<&'static CatalogFlag> = flags
            .par_iter()
            .filter(|f| starts_with_ignore_ascii_case(f.name, p))
            .collect();

        if matches.len() > limit {
            matches.truncate(limit);
            return matches;
        }

        if matches.len() < limit {
            let substr_matches: Vec<&'static CatalogFlag> = flags
                .par_iter()
                .filter(|f| !starts_with_ignore_ascii_case(f.name, p) && contains_ignore_ascii_case(f.name, p))
                .collect();

            for flag in substr_matches {
                if !matches.iter().any(|m| m.name == flag.name) {
                    matches.push(flag);
                    if matches.len() >= limit {
                        break;
                    }
                }
            }
        }

        matches
    }

    pub const BOOLEAN_COMPLETIONS: &'static [CatalogFlag] = &[
        CatalogFlag {
            name: "True",
            category: FlagCategory::Debug,
            description: "Boolean True string value (\"True\")",
            default_val_str: "\"True\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "False",
            category: FlagCategory::Debug,
            description: "Boolean False string value (\"False\")",
            default_val_str: "\"False\"",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "true",
            category: FlagCategory::Debug,
            description: "Boolean true literal (true)",
            default_val_str: "true",
            flag_type: "Bool",
        },
        CatalogFlag {
            name: "false",
            category: FlagCategory::Debug,
            description: "Boolean false literal (false)",
            default_val_str: "false",
            flag_type: "Bool",
        },
    ];

    pub fn autocomplete_booleans(prefix: &str) -> Vec<&'static CatalogFlag> {
        let p = prefix.trim().trim_matches('"');
        if p.is_empty() || p.eq_ignore_ascii_case("true") || p.eq_ignore_ascii_case("false") {
            return Self::BOOLEAN_COMPLETIONS.iter().collect();
        }
        Self::BOOLEAN_COMPLETIONS
            .iter()
            .filter(|f| starts_with_ignore_ascii_case(f.name, p))
            .collect()
    }
}

fn default_flag_scope() -> FlagScope {
    FlagScope::Shared
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OnlineFlagItem {
    pub name: String,
    pub category: FlagCategory,
    #[serde(default = "default_flag_scope")]
    pub scope: FlagScope,
    pub description: String,
    pub default_val_str: String,
    pub flag_type: String,
}

impl OnlineFlagItem {
    pub fn parsed_default(&self) -> Value {
        serde_json::from_str(&self.default_val_str).unwrap_or(json!(self.default_val_str))
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FastFlagCatalogCache {
    pub version: u32,
    pub last_synced_utc: String,
    pub total_count: usize,
    pub sources: Vec<String>,
    pub flags: Vec<OnlineFlagItem>,
}

#[derive(Debug, Clone, Copy)]
pub struct AggregatorEndpoint {
    pub name: &'static str,
    pub url: &'static str,
    pub is_player: bool,
    pub is_studio: bool,
}

pub struct DynamicFlagAggregator;

impl DynamicFlagAggregator {
    pub const ENDPOINTS: &'static [AggregatorEndpoint] = &[
        AggregatorEndpoint {
            name: "PCDesktopClient",
            url: "https://clientsettingscdn.roblox.com/v1/settings/application?applicationName=PCDesktopClient",
            is_player: true,
            is_studio: false,
        },
        AggregatorEndpoint {
            name: "PCStudioApp",
            url: "https://clientsettingscdn.roblox.com/v1/settings/application?applicationName=PCStudioApp",
            is_player: false,
            is_studio: true,
        },
        AggregatorEndpoint {
            name: "PCStudioBootstrapper",
            url: "https://clientsettingscdn.roblox.com/v1/settings/application?applicationName=PCStudioBootstrapper",
            is_player: false,
            is_studio: true,
        },
        AggregatorEndpoint {
            name: "PCClientBootstrapper",
            url: "https://clientsettingscdn.roblox.com/v1/settings/application?applicationName=PCClientBootstrapper",
            is_player: true,
            is_studio: false,
        },
        AggregatorEndpoint {
            name: "WindowsStudio",
            url: "https://clientsettingscdn.roblox.com/v1/settings/application?applicationName=WindowsStudio",
            is_player: false,
            is_studio: true,
        },
    ];

    /// Creates a dedicated ureq::Agent configured with the native-tls (Schannel on Windows) TLS backend.
    pub fn create_agent() -> Result<ureq::Agent, String> {
        let tls = ureq::native_tls::TlsConnector::new()
            .map_err(|e| format!("Failed to initialize native-tls connector: {}", e))?;

        Ok(ureq::builder()
            .tls_connector(std::sync::Arc::new(tls))
            .timeout(std::time::Duration::from_secs(12))
            .user_agent("OxideStrap/1.0 (Windows NT 10.0; Win64; x64; RobloxBootstrapper)")
            .build())
    }

    /// Fetches an endpoint using a provided ureq::Agent (enables HTTP keep-alive and TLS session reuse)
    pub fn fetch_endpoint_with_agent(agent: &ureq::Agent, url: &str) -> Result<HashMap<String, String>, String> {
        let resp = agent
            .get(url)
            .call()
            .map_err(|e| format!("CDN HTTP request failed for {}: {}", url, e))?;

        let body = resp
            .into_string()
            .map_err(|e| format!("Failed to read response body: {}", e))?;

        let val: Value = serde_json::from_str(&body)
            .map_err(|e| format!("Failed to parse JSON: {}", e))?;

        let settings = val
            .get("applicationSettings")
            .and_then(|v| v.as_object())
            .ok_or_else(|| "Missing 'applicationSettings' object".to_string())?;

        let mut map = HashMap::with_capacity(settings.len());
        for (k, v) in settings {
            let v_str = match v {
                Value::String(s) => s.clone(),
                Value::Bool(b) => if *b { "True".to_string() } else { "False".to_string() },
                Value::Number(n) => n.to_string(),
                Value::Null => "null".to_string(),
                _ => v.to_string(),
            };
            map.insert(k.clone(), v_str);
        }

        Ok(map)
    }

    /// Fetches a single endpoint by creating a standalone TLS agent
    pub fn fetch_endpoint(url: &str) -> Result<HashMap<String, String>, String> {
        let agent = Self::create_agent()?;
        Self::fetch_endpoint_with_agent(&agent, url)
    }

    pub fn fetch_all() -> Result<Vec<OnlineFlagItem>, String> {
        let mut merged: HashMap<String, (String, bool, bool)> = HashMap::with_capacity(35000);
        let mut successful_sources = Vec::new();

        let agent = Self::create_agent()?;

        for ep in Self::ENDPOINTS {
            match Self::fetch_endpoint_with_agent(&agent, ep.url) {
                Ok(settings) => {
                    successful_sources.push(ep.name.to_string());
                    for (k, v) in settings {
                        merged
                            .entry(k)
                            .and_modify(|(val, in_p, in_s)| {
                                if ep.is_player {
                                    *in_p = true;
                                }
                                if ep.is_studio {
                                    *in_s = true;
                                }
                                if val.is_empty() {
                                    *val = v.clone();
                                }
                            })
                            .or_insert((v, ep.is_player, ep.is_studio));
                    }
                }
                Err(err) => {
                    eprintln!("[DynamicFlagAggregator] Warning: Endpoint {} failed: {}", ep.name, err);
                }
            }
        }

        if merged.is_empty() {
            return Err("All Roblox settings CDN endpoints unreachable".to_string());
        }

        let items = Self::build_catalog(merged);
        Ok(items)
    }

    pub fn classify_scope(name: &str, in_player: bool, in_studio: bool) -> FlagScope {
        let is_studio_named = contains_ignore_ascii_case(name, "studio")
            || contains_ignore_ascii_case(name, "ribbon")
            || contains_ignore_ascii_case(name, "scripteditor")
            || contains_ignore_ascii_case(name, "pluginmanager")
            || contains_ignore_ascii_case(name, "debugger")
            || contains_ignore_ascii_case(name, "robloxplugin");

        let is_player_named = contains_ignore_ascii_case(name, "ingamemenu")
            || contains_ignore_ascii_case(name, "gamepad")
            || contains_ignore_ascii_case(name, "touch")
            || contains_ignore_ascii_case(name, "voicechat")
            || contains_ignore_ascii_case(name, "bubblechat")
            || contains_ignore_ascii_case(name, "spatialaudio")
            || contains_ignore_ascii_case(name, "playergui");

        if in_player && in_studio {
            FlagScope::Shared
        } else if in_studio {
            FlagScope::Studio
        } else if in_player {
            if is_studio_named {
                FlagScope::Studio
            } else if is_player_named {
                FlagScope::Player
            } else if contains_ignore_ascii_case(name, "render")
                || contains_ignore_ascii_case(name, "graphics")
                || contains_ignore_ascii_case(name, "taskscheduler")
                || contains_ignore_ascii_case(name, "fps")
                || contains_ignore_ascii_case(name, "vulkan")
                || contains_ignore_ascii_case(name, "d3d")
                || contains_ignore_ascii_case(name, "physics")
                || contains_ignore_ascii_case(name, "luau")
            {
                FlagScope::Shared
            } else {
                FlagScope::Player
            }
        } else {
            if is_studio_named {
                FlagScope::Studio
            } else if is_player_named {
                FlagScope::Player
            } else {
                FlagScope::Shared
            }
        }
    }

    pub fn build_catalog(merged: HashMap<String, (String, bool, bool)>) -> Vec<OnlineFlagItem> {
        let mut curated_map: HashMap<&'static str, &'static CatalogFlag> =
            HashMap::with_capacity(FlagCatalog::ALL_FLAGS.len());
        for flag in FlagCatalog::ALL_FLAGS.iter() {
            curated_map.insert(flag.name, flag);
        }

        let mut items = Vec::with_capacity(merged.len() + FlagCatalog::ALL_FLAGS.len());
        let mut used_curated = HashSet::with_capacity(FlagCatalog::ALL_FLAGS.len());

        for (name, (val, in_p, in_s)) in merged {
            let scope = Self::classify_scope(&name, in_p, in_s);
            if let Some(curated) = curated_map.get(name.as_str()) {
                used_curated.insert(curated.name);
                items.push(OnlineFlagItem {
                    name: curated.name.to_string(),
                    category: curated.category,
                    scope,
                    description: curated.description.to_string(),
                    default_val_str: if val.is_empty() { curated.default_val_str.to_string() } else { val },
                    flag_type: curated.flag_type.to_string(),
                });
            } else {
                let category = infer_category(&name);
                let flag_type = infer_flag_type(&name, &val).to_string();
                let description = match scope {
                    FlagScope::Studio => "Roblox Studio dynamic FastFlag".to_string(),
                    FlagScope::Player => "Roblox Player dynamic FastFlag".to_string(),
                    FlagScope::Shared => "Roblox engine dynamic FastFlag".to_string(),
                };
                items.push(OnlineFlagItem {
                    name,
                    category,
                    scope,
                    description,
                    default_val_str: val,
                    flag_type,
                });
            }
        }

        for curated in FlagCatalog::ALL_FLAGS.iter() {
            if !used_curated.contains(curated.name) {
                let scope = Self::classify_scope(curated.name, true, false);
                items.push(OnlineFlagItem {
                    name: curated.name.to_string(),
                    category: curated.category,
                    scope,
                    description: curated.description.to_string(),
                    default_val_str: curated.default_val_str.to_string(),
                    flag_type: curated.flag_type.to_string(),
                });
            }
        }

        items.sort_by(|a, b| a.name.cmp(&b.name));
        items
    }

    pub fn build_catalog_items_from_flat_map(map: &HashMap<String, String>) -> Vec<OnlineFlagItem> {
        let mut merged = HashMap::with_capacity(map.len());
        for (k, v) in map {
            let is_studio = contains_ignore_ascii_case(k, "studio");
            merged.insert(k.clone(), (v.clone(), !is_studio, is_studio));
        }
        Self::build_catalog(merged)
    }
}

pub struct OnlineFlagCatalog;

#[allow(dead_code)]
impl OnlineFlagCatalog {
    pub const CDN_URL: &'static str = FlagCatalog::CDN_URL;

    pub fn cache_path() -> PathBuf {
        FlagCatalog::cache_path()
    }

    pub fn default_local_cache_path() -> PathBuf {
        FlagCatalog::default_local_cache_path()
    }

    /// Fetches all flags dynamically across all live Roblox CDN endpoints and writes them to local persistent cache
    pub fn fetch_and_cache() -> Result<Vec<OnlineFlagItem>, String> {
        let items = DynamicFlagAggregator::fetch_all()?;
        let now_utc = chrono::Utc::now().to_rfc3339();
        let cache = FastFlagCatalogCache {
            version: 2,
            last_synced_utc: now_utc,
            total_count: items.len(),
            sources: vec![
                "PCDesktopClient".to_string(),
                "PCStudioApp".to_string(),
                "PCStudioBootstrapper".to_string(),
                "PCClientBootstrapper".to_string(),
            ],
            flags: items.clone(),
        };

        let cache_file = Self::cache_path();
        let _ = Self::save_cache_to_path(&cache, &cache_file);
        if !cfg!(test) && !crate::launcher::gpu_driver::is_test_harness_active() {
            let default_cache = Self::default_local_cache_path();
            if default_cache != cache_file {
                let _ = Self::save_cache_to_path(&cache, &default_cache);
            }
        }

        Ok(items)
    }

    /// Loads cached online flags from disk if available
    pub fn load_cached() -> Option<Vec<OnlineFlagItem>> {
        let cache_file = Self::cache_path();
        if let Ok(items) = Self::load_cache_from_path(&cache_file) {
            if !items.is_empty() {
                return Some(items);
            }
        }

        if !cfg!(test) && !crate::launcher::gpu_driver::is_test_harness_active() {
            let default_cache = Self::default_local_cache_path();
            if default_cache != cache_file && default_cache.exists() {
                if let Ok(items) = Self::load_cache_from_path(&default_cache) {
                    if !items.is_empty() {
                        return Some(items);
                    }
                }
            }
        }

        None
    }

    pub fn save_cache_to_path(cache: &FastFlagCatalogCache, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }

        let serialized = serde_json::to_string(cache)
            .map_err(|e| format!("Failed to serialize catalog cache: {}", e))?;

        crate::config::atomic_write_file(path, &serialized)
            .map_err(|e| format!("Failed to write catalog cache to disk: {}", e))?;

        Ok(())
    }

    pub fn load_cache_from_path(path: &Path) -> Result<Vec<OnlineFlagItem>, String> {
        if !path.exists() {
            return Err(format!("Cache file does not exist: {}", path.display()));
        }
        let content = fs::read_to_string(path)
            .map_err(|e| format!("Failed to read cache file: {}", e))?;

        let trimmed = content.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }

        // 1. Try deserializing as FastFlagCatalogCache (versioned format)
        if let Ok(cache) = serde_json::from_str::<FastFlagCatalogCache>(trimmed) {
            if !cache.flags.is_empty() {
                return Ok(cache.flags);
            }
        }

        // 2. Try deserializing as Vec<OnlineFlagItem> (legacy array format)
        if trimmed.starts_with('[') {
            if let Ok(items) = serde_json::from_str::<Vec<OnlineFlagItem>>(trimmed) {
                return Ok(items);
            }
        }

        // 3. Fallback: Parse generic JSON Value (handles legacy {"applicationSettings": { ... }} or flat { "FFlag...": "True" })
        let val: Value = serde_json::from_str(trimmed)
            .map_err(|e| format!("Failed to parse JSON from cache: {}", e))?;

        let obj = if let Some(app_settings) = val.get("applicationSettings").and_then(|v| v.as_object()) {
            app_settings
        } else if let Some(obj) = val.as_object() {
            obj
        } else {
            return Err("Invalid JSON structure in cache".to_string());
        };

        let mut map = HashMap::with_capacity(obj.len());
        for (k, v) in obj {
            let v_str = match v {
                Value::String(s) => s.clone(),
                Value::Bool(b) => if *b { "True".to_string() } else { "False".to_string() },
                Value::Number(n) => n.to_string(),
                Value::Null => "null".to_string(),
                _ => v.to_string(),
            };
            map.insert(k.clone(), v_str);
        }

        Ok(DynamicFlagAggregator::build_catalog_items_from_flat_map(&map))
    }

    pub fn fallback_curated() -> Vec<OnlineFlagItem> {
        FlagCatalog::ALL_FLAGS
            .iter()
            .map(|f| {
                let scope = DynamicFlagAggregator::classify_scope(f.name, true, false);
                OnlineFlagItem {
                    name: f.name.to_string(),
                    category: f.category,
                    scope,
                    description: f.description.to_string(),
                    default_val_str: f.default_val_str.to_string(),
                    flag_type: f.flag_type.to_string(),
                }
            })
            .collect()
    }

    pub fn infer_category(name: &str) -> FlagCategory {
        infer_category(name)
    }
}

#[derive(Debug, Clone, Default)]
pub struct FastFlagFilterState {
    pub cached_query: String,
    pub cached_category: Option<FlagCategory>,
    pub cached_scope: Option<FlagScope>,
    pub cached_catalog_len: usize,
    pub matching_indices: Vec<usize>,
}

impl FastFlagFilterState {
    pub fn update_if_needed(
        &mut self,
        flags: &[OnlineFlagItem],
        query: &str,
        category: Option<FlagCategory>,
        scope: Option<FlagScope>,
    ) {
        let q_trimmed = query.trim();
        let query_changed = self.cached_query != q_trimmed;
        let category_changed = self.cached_category != category;
        let scope_changed = self.cached_scope != scope;
        let len_changed = self.cached_catalog_len != flags.len();

        if !query_changed && !category_changed && !scope_changed && !len_changed {
            return;
        }

        self.cached_query = q_trimmed.to_string();
        self.cached_category = category;
        self.cached_scope = scope;
        self.cached_catalog_len = flags.len();

        if flags.is_empty() {
            self.matching_indices.clear();
            return;
        }

        let q = self.cached_query.as_str();
        let cat = self.cached_category;
        let scp = self.cached_scope;

        if q.is_empty() && cat.is_none() && scp.is_none() {
            self.matching_indices = (0..flags.len()).collect();
            return;
        }

        self.matching_indices = flags
            .par_iter()
            .enumerate()
            .filter_map(|(idx, flag)| {
                if let Some(c) = cat {
                    if flag.category != c {
                        return None;
                    }
                }
                if let Some(s) = scp {
                    if flag.scope != s {
                        return None;
                    }
                }
                if !q.is_empty()
                    && !contains_ignore_ascii_case(&flag.name, q)
                    && !contains_ignore_ascii_case(&flag.description, q)
                {
                    return None;
                }
                Some(idx)
            })
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_flag_catalog_search_parallel() {
        let results = FlagCatalog::search("fps");
        assert!(!results.is_empty(), "Search should find FPS flags");
        assert!(results.iter().any(|f| f.name == "DFIntTaskSchedulerTargetFps"));

        let empty = FlagCatalog::search("");
        assert!(!empty.is_empty(), "Empty search query should return catalog flags");
        assert!(empty.len() >= FlagCatalog::ALL_FLAGS.len());
    }

    #[test]
    fn test_flag_catalog_autocomplete_parallel() {
        let matches = FlagCatalog::autocomplete_prefix("DFInt", 5);
        assert!(!matches.is_empty());
        assert!(matches.len() <= 5);
        for m in &matches {
            assert!(m.name.to_lowercase().contains("dfint"));
        }
    }

    #[test]
    fn test_flag_catalog_autocomplete_booleans() {
        let all_bools = FlagCatalog::autocomplete_booleans("");
        assert_eq!(all_bools.len(), 4);
        assert_eq!(all_bools[0].name, "True");
        assert_eq!(all_bools[1].name, "False");
        assert_eq!(all_bools[2].name, "true");
        assert_eq!(all_bools[3].name, "false");

        let t_bools = FlagCatalog::autocomplete_booleans("t");
        assert_eq!(t_bools.len(), 2);
        assert_eq!(t_bools[0].name, "True");
        assert_eq!(t_bools[1].name, "true");

        let f_bools = FlagCatalog::autocomplete_booleans("Fal");
        assert_eq!(f_bools.len(), 2);
        assert_eq!(f_bools[0].name, "False");
        assert_eq!(f_bools[1].name, "false");
    }

    #[test]
    fn test_online_catalog_cdn_fetch_and_cache() {
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                crate::config::Paths::set_test_oxidestrap_dir(None);
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_test_cdn_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);
        let _guard = Guard(temp_dir.clone());
        crate::config::Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));

        // Ensure no pre-existing cache exists in the isolated test dir
        let expected_cache_file = temp_dir.join(FlagCatalog::CACHE_FILE_NAME);
        if expected_cache_file.exists() {
            let _ = fs::remove_file(&expected_cache_file);
        }

        // Test real online fetch and cache creation
        let items = OnlineFlagCatalog::fetch_and_cache()
            .expect("Online catalog CDN fetch must succeed via native-tls agent");
        assert!(
            items.len() > 20000,
            "Online catalog fetch must retrieve > 20,000 flags, got {}",
            items.len()
        );

        // Verify the cache file was actually generated on disk in the isolated directory
        assert!(expected_cache_file.exists(), "Cache file must exist in test dir after sync");
        let metadata = fs::metadata(&expected_cache_file).expect("Must read cache metadata");
        assert!(metadata.len() > 500_000, "Cache file size must be substantial (> 500 KB)");

        // Verify flag lookup in the freshly populated catalog
        let has_task_scheduler = items.iter().any(|f| f.name.contains("TaskSchedulerTargetFps"));
        assert!(has_task_scheduler, "Should find TaskSchedulerTargetFps in retrieved items");

        // Verify loaded cache from the isolated file
        let loaded = OnlineFlagCatalog::load_cached().expect("Must load cached flags from test dir");
        assert_eq!(loaded.len(), items.len(), "Loaded cache item count must match fetched items");
    }

    #[test]
    fn test_catalog_corrupt_cache_recovery() {
        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_test_corrupt_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);
        let corrupt_path = temp_dir.join("corrupt_cache.json");
        fs::write(&corrupt_path, b"not valid json at all").unwrap();

        let res = FlagCatalog::load_cache_from_path(&corrupt_path);
        assert!(res.is_err(), "Loading corrupt cache must return error");

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_catalog_empty_cache_graceful() {
        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_test_empty_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);
        let empty_path = temp_dir.join("empty_cache.json");
        fs::write(&empty_path, b"").unwrap();

        let res = FlagCatalog::load_cache_from_path(&empty_path);
        assert!(res.is_ok(), "Loading empty cache must return Ok empty map");
        assert!(res.unwrap().is_empty());

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_infer_flag_type_and_category() {
        assert_eq!(infer_flag_type("FFlagTest", "True"), "Bool");
        assert_eq!(infer_flag_type("DFIntTargetFps", "60"), "Int");
        assert_eq!(infer_flag_type("FStringTitle", "Hello"), "String");
        assert_eq!(infer_category("FFlagDebugGraphicsPreferVulkan"), FlagCategory::Graphics);
        assert_eq!(infer_category("FFlagEnableSpatialAudio"), FlagCategory::Audio);
        assert_eq!(infer_category("DFIntTaskSchedulerTargetFps"), FlagCategory::Performance);
    }

    #[test]
    fn test_multi_endpoint_merging_handles_overlaps_and_uniques() {
        let mut merged = HashMap::new();
        // Flag present only in player
        merged.insert("FFlagPlayerSpecificTest".to_string(), ("True".to_string(), true, false));
        // Flag present only in studio
        merged.insert("FFlagStudioRibbonSpecificTest".to_string(), ("True".to_string(), false, true));
        // Flag present in both (overlapping)
        merged.insert("DFIntSharedFpsSetting".to_string(), ("144".to_string(), true, true));

        let catalog = DynamicFlagAggregator::build_catalog(merged);
        assert!(catalog.len() >= 3);

        let player_flag = catalog.iter().find(|f| f.name == "FFlagPlayerSpecificTest").unwrap();
        assert_eq!(player_flag.scope, FlagScope::Player);

        let studio_flag = catalog.iter().find(|f| f.name == "FFlagStudioRibbonSpecificTest").unwrap();
        assert_eq!(studio_flag.scope, FlagScope::Studio);

        let shared_flag = catalog.iter().find(|f| f.name == "DFIntSharedFpsSetting").unwrap();
        assert_eq!(shared_flag.scope, FlagScope::Shared);
    }

    #[test]
    fn test_scope_inference_keywords() {
        // Studio keywords
        assert_eq!(DynamicFlagAggregator::classify_scope("FFlagStudioRibbonBarV2", false, false), FlagScope::Studio);
        assert_eq!(DynamicFlagAggregator::classify_scope("FFlagScriptEditorLuauLinter", false, false), FlagScope::Studio);
        assert_eq!(DynamicFlagAggregator::classify_scope("FFlagPluginManagerDockWidget", false, false), FlagScope::Studio);

        // Player keywords
        assert_eq!(DynamicFlagAggregator::classify_scope("FFlagInGameMenuModernUI", false, false), FlagScope::Player);
        assert_eq!(DynamicFlagAggregator::classify_scope("FFlagEnableSpatialAudio", false, false), FlagScope::Player);
        assert_eq!(DynamicFlagAggregator::classify_scope("FFlagBubbleChatFromService", false, false), FlagScope::Player);

        // Core engine shared keywords
        assert_eq!(DynamicFlagAggregator::classify_scope("DFIntTaskSchedulerTargetFps", true, false), FlagScope::Shared);
        assert_eq!(DynamicFlagAggregator::classify_scope("FFlagDebugGraphicsPreferVulkan", true, false), FlagScope::Shared);
    }

    #[test]
    fn test_cache_roundtrip_version_2() {
        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_cache_v2_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);
        let cache_path = temp_dir.join("catalog_cache.json");

        let test_flags = vec![
            OnlineFlagItem {
                name: "DFIntTaskSchedulerTargetFps".to_string(),
                category: FlagCategory::Performance,
                scope: FlagScope::Shared,
                description: "Custom FPS limit".to_string(),
                default_val_str: "144".to_string(),
                flag_type: "Int".to_string(),
            },
            OnlineFlagItem {
                name: "FFlagStudioDockWidgetV2".to_string(),
                category: FlagCategory::Debug,
                scope: FlagScope::Studio,
                description: "Studio dock widget".to_string(),
                default_val_str: "True".to_string(),
                flag_type: "Bool".to_string(),
            },
        ];

        let cache = FastFlagCatalogCache {
            version: 2,
            last_synced_utc: "2026-10-30T00:00:00Z".to_string(),
            total_count: test_flags.len(),
            sources: vec!["PCDesktopClient".to_string(), "PCStudioApp".to_string()],
            flags: test_flags.clone(),
        };

        assert!(OnlineFlagCatalog::save_cache_to_path(&cache, &cache_path).is_ok());
        let loaded = OnlineFlagCatalog::load_cache_from_path(&cache_path).expect("Must load cache v2");
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].name, test_flags[0].name);
        assert_eq!(loaded[0].scope, FlagScope::Shared);
        assert_eq!(loaded[1].name, test_flags[1].name);
        assert_eq!(loaded[1].scope, FlagScope::Studio);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_filter_state_matching_and_indexing() {
        let flags = vec![
            OnlineFlagItem {
                name: "DFIntTaskSchedulerTargetFps".to_string(),
                category: FlagCategory::Performance,
                scope: FlagScope::Shared,
                description: "Target FPS".to_string(),
                default_val_str: "0".to_string(),
                flag_type: "Int".to_string(),
            },
            OnlineFlagItem {
                name: "FFlagDebugGraphicsPreferVulkan".to_string(),
                category: FlagCategory::Graphics,
                scope: FlagScope::Shared,
                description: "Vulkan renderer".to_string(),
                default_val_str: "True".to_string(),
                flag_type: "Bool".to_string(),
            },
            OnlineFlagItem {
                name: "FFlagStudioRibbonBar".to_string(),
                category: FlagCategory::Debug,
                scope: FlagScope::Studio,
                description: "Studio Ribbon UI".to_string(),
                default_val_str: "True".to_string(),
                flag_type: "Bool".to_string(),
            },
            OnlineFlagItem {
                name: "FFlagEnableSpatialAudio".to_string(),
                category: FlagCategory::Audio,
                scope: FlagScope::Player,
                description: "3D Spatial audio".to_string(),
                default_val_str: "True".to_string(),
                flag_type: "Bool".to_string(),
            },
        ];

        let mut filter = FastFlagFilterState::default();

        // 1. All match when no filter
        filter.update_if_needed(&flags, "", None, None);
        assert_eq!(filter.matching_indices.len(), 4);

        // 2. Filter by Category
        filter.update_if_needed(&flags, "", Some(FlagCategory::Graphics), None);
        assert_eq!(filter.matching_indices.len(), 1);
        assert_eq!(flags[filter.matching_indices[0]].name, "FFlagDebugGraphicsPreferVulkan");

        // 3. Filter by Scope
        filter.update_if_needed(&flags, "", None, Some(FlagScope::Studio));
        assert_eq!(filter.matching_indices.len(), 1);
        assert_eq!(flags[filter.matching_indices[0]].name, "FFlagStudioRibbonBar");

        // 4. Filter by Query
        filter.update_if_needed(&flags, "Audio", None, None);
        assert_eq!(filter.matching_indices.len(), 1);
        assert_eq!(flags[filter.matching_indices[0]].name, "FFlagEnableSpatialAudio");

        // 5. Query matching description
        filter.update_if_needed(&flags, "renderer", None, None);
        assert_eq!(filter.matching_indices.len(), 1);
        assert_eq!(flags[filter.matching_indices[0]].name, "FFlagDebugGraphicsPreferVulkan");

        assert_eq!(
            FlagCatalog::classify_allowlist_status("DFIntTaskSchedulerTargetFps"),
            AllowlistStatus::EngineXmlBacked
        );
        assert_eq!(
            FlagCatalog::classify_allowlist_status("FFlagDisablePostFx"),
            AllowlistStatus::HonoredLocal
        );
        assert_eq!(
            FlagCatalog::classify_allowlist_status("DFIntConnectionMTUSize"),
            AllowlistStatus::MayBeDroppedByAllowlist
        );
    }
}


