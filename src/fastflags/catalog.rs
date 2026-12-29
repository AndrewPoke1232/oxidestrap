use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::sync::OnceLock;
use serde::de::{self, Deserialize, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde_json::{json, Value};

static NEXT_CATALOG_GENERATION: AtomicU64 = AtomicU64::new(1);

#[inline]
fn next_catalog_generation() -> u64 {
    NEXT_CATALOG_GENERATION.fetch_add(1, AtomicOrdering::Relaxed)
}

fn parse_flag_default_value(flag_name: &str, flag_type: &str, default_val_str: &str) -> Value {
    let is_string_type = flag_type.eq_ignore_ascii_case("String")
        || starts_with_ignore_ascii_case(flag_type, "FString")
        || starts_with_ignore_ascii_case(flag_type, "DFString")
        || starts_with_ignore_ascii_case(flag_type, "SFString")
        || starts_with_ignore_ascii_case(flag_name, "FString")
        || starts_with_ignore_ascii_case(flag_name, "DFString")
        || starts_with_ignore_ascii_case(flag_name, "SFString");
    if is_string_type {
        return Value::String(default_val_str.to_string());
    }
    serde_json::from_str(default_val_str).unwrap_or_else(|_| json!(default_val_str))
}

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
        parse_flag_default_value(self.name, self.flag_type, self.default_val_str)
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
            || Self::all_catalog_flags()
                .iter()
                .any(|f| f.name.eq_ignore_ascii_case(name) && f.flag_type.eq_ignore_ascii_case("bool"))
    }

    /// Classifies how a FastFlag behaves under modern Roblox Player Hyperion allowlist enforcement.
    /// `DFIntTaskSchedulerTargetFps` is mirrored into `GlobalBasicSettings_13.xml` + GPU driver sync,
    /// whereas gameplay, physics, RakNet, network, telemetry, and replication DFFlags/FInts are
    /// frequently dropped by Player clients.
    pub fn classify_allowlist_status(name: &str) -> AllowlistStatus {
        let lower = name.to_ascii_lowercase();
        if lower == "dfinttaskschedulertargetfps" {
            return AllowlistStatus::EngineXmlBacked;
        }

        // Check Hyperion-blocked prefixes BEFORE HonoredLocal / ALL_FLAGS fallback so known
        // network/physics/telemetry flags are never misreported as locally honored.
        if lower.starts_with("dfintphysics")
            || lower.starts_with("dfflagphysics")
            || lower.starts_with("dfflagsim")
            || lower.starts_with("dfintconnection")
            || lower.starts_with("fintraknet")
            || lower.starts_with("dfintraknet")
            || lower.starts_with("dfints2physics")
            || lower.starts_with("dfintdatasender")
            || lower.starts_with("dfintclientpacket")
            || lower.starts_with("dfintmaxacceptableupdatedelay")
            || lower.starts_with("dfintlargepacket")
            || lower.starts_with("dfintwaiton")
            || lower.starts_with("dfintmaxphysics")
            || lower.starts_with("fflagdebugdisabletelemetry")
            || lower.starts_with("dfintrobloxtelemetry")
            || lower.starts_with("dfintnetwork")
            || lower.starts_with("fflagnetwork")
            || lower.starts_with("dfintreplication")
            || lower.starts_with("fintinterpol")
            || lower.starts_with("sfint")
            || lower.starts_with("sfflag")
        {
            return AllowlistStatus::MayBeDroppedByAllowlist;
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
            .iter()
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
            .iter()
            .filter(|f| starts_with_ignore_ascii_case(f.name, p))
            .collect();

        if matches.len() > limit {
            matches.truncate(limit);
            return matches;
        }

        if matches.len() < limit {
            let substr_matches: Vec<&'static CatalogFlag> = flags
                .iter()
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
    #[allow(dead_code)]
    pub fn parsed_default(&self) -> Value {
        parse_flag_default_value(&self.name, &self.flag_type, &self.default_val_str)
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

    /// Returns a shared process-wide ureq::Agent configured with the native-tls
    /// (Schannel on Windows) TLS backend so callers reuse TLS sessions and connection pools.
    pub fn create_agent() -> Result<ureq::Agent, String> {
        static SHARED_AGENT: OnceLock<ureq::Agent> = OnceLock::new();
        if let Some(agent) = SHARED_AGENT.get() {
            return Ok(agent.clone());
        }

        let tls = ureq::native_tls::TlsConnector::new()
            .map_err(|e| format!("Failed to initialize native-tls connector: {}", e))?;

        let built = ureq::builder()
            .tls_connector(std::sync::Arc::new(tls))
            .max_idle_connections_per_host(8)
            .timeout_connect(std::time::Duration::from_secs(5))
            .timeout(std::time::Duration::from_secs(12))
            .user_agent("OxideStrap/1.0 (Windows NT 10.0; Win64; x64; RobloxBootstrapper)")
            .build();

        let agent = SHARED_AGENT.get_or_init(|| built);
        Ok(agent.clone())
    }

    fn fetch_endpoint_with_agent_classified(
        agent: &ureq::Agent,
        url: &str,
    ) -> Result<HashMap<String, String>, (String, bool)> {
        let resp = agent.get(url).call().map_err(|e| {
            let is_transport = matches!(e, ureq::Error::Transport(_));
            (format!("CDN HTTP request failed for {}: {}", url, e), is_transport)
        })?;

        let body = resp
            .into_string()
            .map_err(|e| (format!("Failed to read response body: {}", e), true))?;

        let val: Value = serde_json::from_str(&body)
            .map_err(|e| (format!("Failed to parse JSON: {}", e), false))?;

        let settings = val
            .get("applicationSettings")
            .and_then(|v| v.as_object())
            .ok_or_else(|| ("Missing 'applicationSettings' object".to_string(), false))?;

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

    /// Fetches an endpoint using a provided ureq::Agent (enables HTTP keep-alive and TLS session reuse)
    pub fn fetch_endpoint_with_agent(agent: &ureq::Agent, url: &str) -> Result<HashMap<String, String>, String> {
        Self::fetch_endpoint_with_agent_classified(agent, url).map_err(|(err, _)| err)
    }

    /// Fetches a single endpoint by creating a standalone TLS agent
    pub fn fetch_endpoint(url: &str) -> Result<HashMap<String, String>, String> {
        let agent = Self::create_agent()?;
        Self::fetch_endpoint_with_agent(&agent, url)
    }

    pub fn fetch_all() -> Result<(Vec<OnlineFlagItem>, Vec<String>), String> {
        let mut merged: HashMap<String, (String, bool, bool)> = HashMap::with_capacity(35000);
        let mut successful_sources = Vec::new();
        let mut consecutive_transport_failures = 0usize;

        let agent = Self::create_agent()?;

        for ep in Self::ENDPOINTS {
            match Self::fetch_endpoint_with_agent_classified(&agent, ep.url) {
                Ok(settings) => {
                    consecutive_transport_failures = 0;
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
                Err((err, is_transport)) => {
                    eprintln!("[DynamicFlagAggregator] Warning: Endpoint {} failed: {}", ep.name, err);
                    if is_transport {
                        consecutive_transport_failures += 1;
                        if consecutive_transport_failures >= 2 {
                            break;
                        }
                    } else {
                        consecutive_transport_failures = 0;
                    }
                }
            }
        }

        if merged.is_empty() {
            return Err("All Roblox settings CDN endpoints unreachable".to_string());
        }

        let items = Self::build_catalog(merged);
        Ok((items, successful_sources))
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

    /// Returns true only when both core CDN sources (`PCDesktopClient` and `PCStudioApp`) succeeded
    /// AND the new catalog has at least 50% of the entry count of any existing on-disk cache.
    pub fn should_persist_catalog_cache(
        new_count: usize,
        successful_sources: &[String],
        existing_cache_path: &Path,
    ) -> bool {
        let has_player = successful_sources.iter().any(|s| s == "PCDesktopClient");
        let has_studio = successful_sources.iter().any(|s| s == "PCStudioApp");
        if !has_player || !has_studio {
            return false;
        }
        if existing_cache_path.is_file() {
            if let Ok(existing) = CompactFlagCatalog::load_cache_from_path(existing_cache_path) {
                let existing_count = existing.len();
                if existing_count > 0 && new_count.saturating_mul(2) < existing_count {
                    return false;
                }
            }
        }
        true
    }

    /// Fetches all flags dynamically across all live Roblox CDN endpoints and writes them to local persistent cache
    pub fn fetch_and_cache() -> Result<Vec<OnlineFlagItem>, String> {
        let (items, successful_sources) = DynamicFlagAggregator::fetch_all()?;
        let now_utc = chrono::Utc::now().to_rfc3339();
        let cache = FastFlagCatalogCache {
            version: 2,
            last_synced_utc: now_utc,
            total_count: items.len(),
            sources: successful_sources,
            flags: items,
        };

        let cache_file = Self::cache_path();
        if Self::should_persist_catalog_cache(cache.total_count, &cache.sources, &cache_file) {
            let _ = Self::save_cache_to_path(&cache, &cache_file);
        }
        if !cfg!(test) && !crate::launcher::gpu_driver::is_test_harness_active() {
            let default_cache = Self::default_local_cache_path();
            if default_cache != cache_file
                && Self::should_persist_catalog_cache(
                    cache.total_count,
                    &cache.sources,
                    &default_cache,
                )
            {
                let _ = Self::save_cache_to_path(&cache, &default_cache);
            }
        }

        Ok(cache.flags)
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
        let file = File::open(path)
            .map_err(|e| format!("Failed to open cache file: {}", e))?;
        let mut reader = BufReader::with_capacity(64 * 1024, file);

        let first_byte = match skip_bom_and_peek_first_non_ws(&mut reader)? {
            Some(b) => b,
            None => return Ok(Vec::new()),
        };

        if first_byte == b'[' {
            // Legacy array format: Vec<OnlineFlagItem>
            return serde_json::from_reader::<_, Vec<OnlineFlagItem>>(reader)
                .map_err(|e| format!("Failed to parse legacy array cache: {}", e));
        }

        if first_byte != b'{' {
            return Err("Invalid JSON structure in cache".to_string());
        }

        // 1. Stream directly as FastFlagCatalogCache (versioned format) without reading whole file into a String
        let start_pos = reader.stream_position().unwrap_or(0);
        if let Ok(cache) = serde_json::from_reader::<_, FastFlagCatalogCache>(&mut reader) {
            return Ok(cache.flags);
        }

        // 2. Fallback: rewind and stream generic JSON Value (handles legacy {"applicationSettings": {...}} or flat dict)
        reader
            .seek(SeekFrom::Start(start_pos))
            .map_err(|e| format!("Failed to rewind cache reader: {}", e))?;
        let val: Value = serde_json::from_reader(reader)
            .map_err(|e| format!("Failed to parse JSON from cache: {}", e))?;

        parse_legacy_value_into_items(&val)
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

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct FastFlagFilterState {
    pub cached_query: String,
    pub cached_category: Option<FlagCategory>,
    pub cached_scope: Option<FlagScope>,
    pub cached_catalog_len: usize,
    pub cached_catalog_identity: u64,
    pub matching_indices: Vec<usize>,
}

impl FastFlagFilterState {
    fn compute_slice_identity(flags: &[OnlineFlagItem]) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (flags.as_ptr() as usize).hash(&mut h);
        flags.len().hash(&mut h);
        for idx in [0usize, flags.len() / 2, flags.len().saturating_sub(1)] {
            if let Some(item) = flags.get(idx) {
                item.name.hash(&mut h);
                item.scope.as_str().hash(&mut h);
                item.category.as_str().hash(&mut h);
            }
        }
        h.finish().max(1)
    }

    #[allow(dead_code)]
    pub fn update_if_needed(
        &mut self,
        flags: &[OnlineFlagItem],
        query: &str,
        category: Option<FlagCategory>,
        scope: Option<FlagScope>,
    ) {
        let q_trimmed = query.trim();
        let identity = Self::compute_slice_identity(flags);
        let query_changed = self.cached_query != q_trimmed;
        let category_changed = self.cached_category != category;
        let scope_changed = self.cached_scope != scope;
        let len_changed = self.cached_catalog_len != flags.len();
        let identity_changed = self.cached_catalog_identity != identity;

        if !query_changed && !category_changed && !scope_changed && !len_changed && !identity_changed {
            return;
        }

        self.cached_query = q_trimmed.to_string();
        self.cached_category = category;
        self.cached_scope = scope;
        self.cached_catalog_len = flags.len();
        self.cached_catalog_identity = identity;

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
            .iter()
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

/// Case-insensitive ASCII lexicographical ordering used for exact O(log N) lookup in `CompactFlagCatalog`.
#[inline]
pub fn cmp_ascii_case_insensitive(a: &str, b: &str) -> Ordering {
    let mut ai = a.bytes();
    let mut bi = b.bytes();
    loop {
        match (ai.next(), bi.next()) {
            (Some(ab), Some(bb)) => {
                let ord = ab.to_ascii_lowercase().cmp(&bb.to_ascii_lowercase());
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
        }
    }
}

/// Case-insensitive lookup for a flag's scope in an `OnlineFlagItem` slice.
/// Uses an O(log N) exact-case fast path only when it directly hits `FlagScope::Studio`
/// (highest precedence), otherwise performs a full case-insensitive scan so mixed-case
/// Studio variants in ASCII-sorted slices are never missed.
#[allow(dead_code)]
pub fn find_online_flag_scope_ci(items: &[OnlineFlagItem], key: &str) -> Option<FlagScope> {
    if items.len() > 256 {
        if let Ok(idx) = items.binary_search_by(|item| item.name.as_str().cmp(key)) {
            if items[idx].scope == FlagScope::Studio {
                return Some(FlagScope::Studio);
            }
        }
    }

    let mut first_scope = None;
    for item in items {
        if item.name.eq_ignore_ascii_case(key) {
            if item.scope == FlagScope::Studio {
                return Some(FlagScope::Studio);
            }
            if first_scope.is_none() {
                first_scope = Some(item.scope);
            }
        }
    }
    first_scope
}

fn skip_bom_and_peek_first_non_ws<R: BufRead>(reader: &mut R) -> Result<Option<u8>, String> {
    // Strip optional UTF-8 BOM if present at start of stream
    {
        let buf = reader
            .fill_buf()
            .map_err(|e| format!("Failed to read cache file: {}", e))?;
        if buf.len() >= 3 && buf[0] == 0xEF && buf[1] == 0xBB && buf[2] == 0xBF {
            reader.consume(3);
        }
    }

    loop {
        let buf = reader
            .fill_buf()
            .map_err(|e| format!("Failed to read cache file: {}", e))?;
        if buf.is_empty() {
            return Ok(None);
        }
        let mut ws_count = 0usize;
        for &b in buf {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                ws_count += 1;
            } else {
                let first = b;
                if ws_count > 0 {
                    reader.consume(ws_count);
                }
                return Ok(Some(first));
            }
        }
        reader.consume(ws_count);
    }
}

fn parse_legacy_value_into_items(val: &Value) -> Result<Vec<OnlineFlagItem>, String> {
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
            Value::Bool(b) => {
                if *b {
                    "True".to_string()
                } else {
                    "False".to_string()
                }
            }
            Value::Number(n) => n.to_string(),
            Value::Null => "null".to_string(),
            _ => v.to_string(),
        };
        map.insert(k.clone(), v_str);
    }

    Ok(DynamicFlagAggregator::build_catalog_items_from_flat_map(&map))
}

const DEF_SENTINEL_LEN: u16 = u16::MAX;
const DEF_TAG_EMPTY: u32 = 0;
const DEF_TAG_TRUE_CAP: u32 = 1;
const DEF_TAG_FALSE_CAP: u32 = 2;
const DEF_TAG_TRUE_LOW: u32 = 3;
const DEF_TAG_FALSE_LOW: u32 = 4;
const DEF_TAG_ZERO: u32 = 5;
const DEF_TAG_ONE: u32 = 6;
const DEF_TAG_QUOTED_TRUE: u32 = 7;
const DEF_TAG_QUOTED_FALSE: u32 = 8;
const DEF_TAG_NULL: u32 = 9;
const DEF_TAG_OVERFLOW_BASE: u32 = 16;

const TYPE_TAG_BOOL: u8 = 0;
const TYPE_TAG_INT: u8 = 1;
const TYPE_TAG_STRING: u8 = 2;
const TYPE_TAG_LOG: u8 = 3;
const TYPE_TAG_CUSTOM: u8 = 4;

#[inline]
fn pack_meta(category: FlagCategory, scope: FlagScope, type_tag: u8) -> u8 {
    let cat_bits: u8 = match category {
        FlagCategory::Performance => 0,
        FlagCategory::Graphics => 1,
        FlagCategory::Lighting => 2,
        FlagCategory::Network => 3,
        FlagCategory::Audio => 4,
        FlagCategory::Debug => 5,
        FlagCategory::Controls => 6,
    };
    let scope_bits: u8 = match scope {
        FlagScope::Player => 0,
        FlagScope::Studio => 1,
        FlagScope::Shared => 2,
    };
    (cat_bits & 0x07) | ((scope_bits & 0x03) << 3) | ((type_tag & 0x07) << 5)
}

#[inline]
fn unpack_category(meta: u8) -> FlagCategory {
    match meta & 0x07 {
        0 => FlagCategory::Performance,
        1 => FlagCategory::Graphics,
        2 => FlagCategory::Lighting,
        3 => FlagCategory::Network,
        4 => FlagCategory::Audio,
        5 => FlagCategory::Debug,
        _ => FlagCategory::Controls,
    }
}

#[inline]
fn unpack_scope(meta: u8) -> FlagScope {
    match (meta >> 3) & 0x03 {
        0 => FlagScope::Player,
        1 => FlagScope::Studio,
        _ => FlagScope::Shared,
    }
}

#[inline]
fn unpack_type_tag(meta: u8) -> u8 {
    (meta >> 5) & 0x07
}

#[inline]
fn encode_default_sentinel(val: &str) -> Option<u32> {
    match val {
        "" => Some(DEF_TAG_EMPTY),
        "True" => Some(DEF_TAG_TRUE_CAP),
        "False" => Some(DEF_TAG_FALSE_CAP),
        "true" => Some(DEF_TAG_TRUE_LOW),
        "false" => Some(DEF_TAG_FALSE_LOW),
        "0" => Some(DEF_TAG_ZERO),
        "1" => Some(DEF_TAG_ONE),
        "\"True\"" => Some(DEF_TAG_QUOTED_TRUE),
        "\"False\"" => Some(DEF_TAG_QUOTED_FALSE),
        "null" => Some(DEF_TAG_NULL),
        _ => None,
    }
}

#[inline]
fn decode_default_sentinel(tag: u32) -> Option<&'static str> {
    match tag {
        DEF_TAG_EMPTY => Some(""),
        DEF_TAG_TRUE_CAP => Some("True"),
        DEF_TAG_FALSE_CAP => Some("False"),
        DEF_TAG_TRUE_LOW => Some("true"),
        DEF_TAG_FALSE_LOW => Some("false"),
        DEF_TAG_ZERO => Some("0"),
        DEF_TAG_ONE => Some("1"),
        DEF_TAG_QUOTED_TRUE => Some("\"True\""),
        DEF_TAG_QUOTED_FALSE => Some("\"False\""),
        DEF_TAG_NULL => Some("null"),
        _ => None,
    }
}

#[inline]
fn encode_type_tag(flag_type: &str) -> u8 {
    match flag_type {
        "Bool" => TYPE_TAG_BOOL,
        "Int" => TYPE_TAG_INT,
        "String" => TYPE_TAG_STRING,
        "Log" => TYPE_TAG_LOG,
        _ => TYPE_TAG_CUSTOM,
    }
}

#[inline]
fn decode_static_type(tag: u8) -> Option<&'static str> {
    match tag {
        TYPE_TAG_BOOL => Some("Bool"),
        TYPE_TAG_INT => Some("Int"),
        TYPE_TAG_STRING => Some("String"),
        TYPE_TAG_LOG => Some("Log"),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy)]
struct CompactFlagEntry {
    name_off: u32,
    def_off_or_tag: u32,
    name_len: u16,
    def_len: u16,
    desc_idx: u16,
    packed_meta: u8,
}

/// Zero-allocation borrowed view of a single flag inside `CompactFlagCatalog`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompactFlagView<'a> {
    pub name: &'a str,
    pub category: FlagCategory,
    pub scope: FlagScope,
    pub description: &'a str,
    pub default_val_str: &'a str,
    pub flag_type: &'a str,
}

impl<'a> CompactFlagView<'a> {
    pub fn parsed_default(&self) -> Value {
        parse_flag_default_value(self.name, self.flag_type, self.default_val_str)
    }

    pub fn to_online_item(&self) -> OnlineFlagItem {
        OnlineFlagItem {
            name: self.name.to_string(),
            category: self.category,
            scope: self.scope,
            description: self.description.to_string(),
            default_val_str: self.default_val_str.to_string(),
            flag_type: self.flag_type.to_string(),
        }
    }
}

/// Arena-backed FastFlag catalog storing 29,000+ flags in ~1.7-1.9 MB across ~4 heap allocations
/// (down from ~14.7 MB and ~117,000 String allocations) with guaranteed O(log N) case-insensitive lookup.
#[derive(Debug, Clone)]
pub struct CompactFlagCatalog {
    generation: u64,
    names: String,
    defaults: String,
    desc_table: Vec<String>,
    entries: Vec<CompactFlagEntry>,
    overflow_defaults: Vec<String>,
    overflow_descs: Vec<(u32, String)>,
    custom_types: Vec<(u32, String)>,
}

impl Default for CompactFlagCatalog {
    fn default() -> Self {
        Self::new()
    }
}

struct CompactCatalogBuilder {
    names: String,
    defaults: String,
    desc_table: Vec<String>,
    desc_dedup: HashMap<String, u16>,
    entries: Vec<CompactFlagEntry>,
    overflow_defaults: Vec<String>,
    overflow_descs: Vec<(u32, String)>,
    custom_types: Vec<(u32, String)>,
}

impl CompactCatalogBuilder {
    fn with_capacity(est_entries: usize) -> Self {
        Self {
            names: String::with_capacity(est_entries.saturating_mul(36)),
            defaults: String::with_capacity(est_entries.saturating_mul(6)),
            desc_table: Vec::with_capacity(96),
            desc_dedup: HashMap::with_capacity(96),
            entries: Vec::with_capacity(est_entries),
            overflow_defaults: Vec::new(),
            overflow_descs: Vec::new(),
            custom_types: Vec::new(),
        }
    }

    fn push(
        &mut self,
        name: &str,
        category: FlagCategory,
        scope: FlagScope,
        description: &str,
        default_val_str: &str,
        flag_type: &str,
    ) {
        let name_slice = if name.len() <= u16::MAX as usize {
            name
        } else {
            let mut end = u16::MAX as usize;
            while end > 0 && !name.is_char_boundary(end) {
                end -= 1;
            }
            &name[..end]
        };
        let Ok(name_off) = u32::try_from(self.names.len()) else {
            return;
        };
        self.names.push_str(name_slice);
        let name_len = name_slice.len() as u16;

        let (def_off_or_tag, def_len) = if let Some(tag) = encode_default_sentinel(default_val_str) {
            (tag, DEF_SENTINEL_LEN)
        } else if default_val_str.len() < DEF_SENTINEL_LEN as usize {
            if let Ok(off) = u32::try_from(self.defaults.len()) {
                self.defaults.push_str(default_val_str);
                (off, default_val_str.len() as u16)
            } else {
                let idx = self.overflow_defaults.len() as u32;
                self.overflow_defaults.push(default_val_str.to_string());
                (DEF_TAG_OVERFLOW_BASE + idx, DEF_SENTINEL_LEN)
            }
        } else {
            let idx = self.overflow_defaults.len() as u32;
            self.overflow_defaults.push(default_val_str.to_string());
            (DEF_TAG_OVERFLOW_BASE + idx, DEF_SENTINEL_LEN)
        };

        let Ok(raw_entry_idx) = u32::try_from(self.entries.len()) else {
            return;
        };

        let desc_idx = if let Some(&idx) = self.desc_dedup.get(description) {
            idx
        } else if self.desc_table.len() < u16::MAX as usize {
            let idx = self.desc_table.len() as u16;
            let owned = description.to_string();
            self.desc_table.push(owned.clone());
            self.desc_dedup.insert(owned, idx);
            idx
        } else {
            self.overflow_descs.push((raw_entry_idx, description.to_string()));
            u16::MAX
        };

        let type_tag = encode_type_tag(flag_type);
        if type_tag == TYPE_TAG_CUSTOM {
            self.custom_types.push((raw_entry_idx, flag_type.to_string()));
        }

        self.entries.push(CompactFlagEntry {
            name_off,
            def_off_or_tag,
            name_len,
            def_len,
            desc_idx,
            packed_meta: pack_meta(category, scope, type_tag),
        });
    }

    fn finish(mut self) -> CompactFlagCatalog {
        let names_ref = self.names.as_str();
        if self.overflow_descs.is_empty() && self.custom_types.is_empty() {
            self.entries.sort_by(|a, b| {
                let na = &names_ref[a.name_off as usize..a.name_off as usize + a.name_len as usize];
                let nb = &names_ref[b.name_off as usize..b.name_off as usize + b.name_len as usize];
                cmp_ascii_case_insensitive(na, nb).then_with(|| na.cmp(nb))
            });
        } else {
            // Sort by index permutation and remap overflow_descs / custom_types to post-sort
            // dense entry indices so empty names can never collide on `name_off`.
            let mut order: Vec<usize> = (0..self.entries.len()).collect();
            order.sort_by(|&ia, &ib| {
                let a = &self.entries[ia];
                let b = &self.entries[ib];
                let na = &names_ref[a.name_off as usize..a.name_off as usize + a.name_len as usize];
                let nb = &names_ref[b.name_off as usize..b.name_off as usize + b.name_len as usize];
                cmp_ascii_case_insensitive(na, nb)
                    .then_with(|| na.cmp(nb))
                    .then_with(|| ia.cmp(&ib))
            });
            let mut old_to_new = vec![0u32; order.len()];
            let mut sorted_entries = Vec::with_capacity(order.len());
            for (new_idx, &old_idx) in order.iter().enumerate() {
                old_to_new[old_idx] = new_idx as u32;
                sorted_entries.push(self.entries[old_idx]);
            }
            self.entries = sorted_entries;
            for (idx, _) in &mut self.overflow_descs {
                *idx = old_to_new[*idx as usize];
            }
            self.overflow_descs.sort_by_key(|(idx, _)| *idx);
            for (idx, _) in &mut self.custom_types {
                *idx = old_to_new[*idx as usize];
            }
            self.custom_types.sort_by_key(|(idx, _)| *idx);
        }

        self.names.shrink_to_fit();
        self.defaults.shrink_to_fit();
        self.desc_table.shrink_to_fit();
        self.entries.shrink_to_fit();
        self.overflow_defaults.shrink_to_fit();
        self.overflow_descs.shrink_to_fit();
        self.custom_types.shrink_to_fit();

        CompactFlagCatalog {
            generation: next_catalog_generation(),
            names: self.names,
            defaults: self.defaults,
            desc_table: self.desc_table,
            entries: self.entries,
            overflow_defaults: self.overflow_defaults,
            overflow_descs: self.overflow_descs,
            custom_types: self.custom_types,
        }
    }
}

struct ReuseStringSeed<'a>(&'a mut String);

impl<'de, 'a> DeserializeSeed<'de> for ReuseStringSeed<'a> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        struct ReuseStrVisitor<'a>(&'a mut String);

        impl<'de, 'a> Visitor<'de> for ReuseStrVisitor<'a> {
            type Value = ();

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a string")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<(), E> {
                self.0.clear();
                self.0.push_str(v);
                Ok(())
            }

            fn visit_string<E: de::Error>(self, v: String) -> Result<(), E> {
                self.0.clear();
                self.0.push_str(&v);
                Ok(())
            }
        }

        deserializer.deserialize_str(ReuseStrVisitor(self.0))
    }
}

#[derive(Default)]
struct FlagScratch {
    name: String,
    description: String,
    default_val_str: String,
    flag_type: String,
}

enum FlagItemField {
    Name,
    Category,
    Scope,
    Description,
    DefaultValStr,
    FlagType,
    Ignore,
}

impl<'de> Deserialize<'de> for FlagItemField {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct FieldVisitor;

        impl<'de> Visitor<'de> for FieldVisitor {
            type Value = FlagItemField;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("flag item field name")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<FlagItemField, E> {
                Ok(match v {
                    "name" => FlagItemField::Name,
                    "category" => FlagItemField::Category,
                    "scope" => FlagItemField::Scope,
                    "description" => FlagItemField::Description,
                    "default_val_str" => FlagItemField::DefaultValStr,
                    "flag_type" => FlagItemField::FlagType,
                    _ => FlagItemField::Ignore,
                })
            }
        }

        deserializer.deserialize_identifier(FieldVisitor)
    }
}

struct CompactFlagItemSeed<'a> {
    builder: &'a mut CompactCatalogBuilder,
    scratch: &'a mut FlagScratch,
}

impl<'de, 'a> DeserializeSeed<'de> for CompactFlagItemSeed<'a> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        struct ItemVisitor<'a> {
            builder: &'a mut CompactCatalogBuilder,
            scratch: &'a mut FlagScratch,
        }

        impl<'de, 'a> Visitor<'de> for ItemVisitor<'a> {
            type Value = ();

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("OnlineFlagItem object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
                self.scratch.name.clear();
                self.scratch.description.clear();
                self.scratch.default_val_str.clear();
                self.scratch.flag_type.clear();

                let mut saw_name = false;
                let mut category: Option<FlagCategory> = None;
                let mut scope: Option<FlagScope> = None;
                let mut saw_desc = false;
                let mut saw_default = false;
                let mut saw_type = false;

                while let Some(field) = map.next_key::<FlagItemField>()? {
                    match field {
                        FlagItemField::Name => {
                            map.next_value_seed(ReuseStringSeed(&mut self.scratch.name))?;
                            saw_name = true;
                        }
                        FlagItemField::Category => {
                            category = Some(map.next_value::<FlagCategory>()?);
                        }
                        FlagItemField::Scope => {
                            scope = Some(map.next_value::<FlagScope>()?);
                        }
                        FlagItemField::Description => {
                            map.next_value_seed(ReuseStringSeed(&mut self.scratch.description))?;
                            saw_desc = true;
                        }
                        FlagItemField::DefaultValStr => {
                            map.next_value_seed(ReuseStringSeed(&mut self.scratch.default_val_str))?;
                            saw_default = true;
                        }
                        FlagItemField::FlagType => {
                            map.next_value_seed(ReuseStringSeed(&mut self.scratch.flag_type))?;
                            saw_type = true;
                        }
                        FlagItemField::Ignore => {
                            let _ = map.next_value::<de::IgnoredAny>()?;
                        }
                    }
                }

                if !saw_name {
                    return Err(de::Error::missing_field("name"));
                }
                let category = category.ok_or_else(|| de::Error::missing_field("category"))?;
                if !saw_desc {
                    return Err(de::Error::missing_field("description"));
                }
                if !saw_default {
                    return Err(de::Error::missing_field("default_val_str"));
                }
                if !saw_type {
                    return Err(de::Error::missing_field("flag_type"));
                }

                self.builder.push(
                    &self.scratch.name,
                    category,
                    scope.unwrap_or_else(default_flag_scope),
                    &self.scratch.description,
                    &self.scratch.default_val_str,
                    &self.scratch.flag_type,
                );
                Ok(())
            }
        }

        deserializer.deserialize_map(ItemVisitor {
            builder: self.builder,
            scratch: self.scratch,
        })
    }
}

struct CompactFlagSeqSeed<'a> {
    builder: &'a mut CompactCatalogBuilder,
    scratch: &'a mut FlagScratch,
}

impl<'de, 'a> DeserializeSeed<'de> for CompactFlagSeqSeed<'a> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        struct SeqVisitor<'a> {
            builder: &'a mut CompactCatalogBuilder,
            scratch: &'a mut FlagScratch,
        }

        impl<'de, 'a> Visitor<'de> for SeqVisitor<'a> {
            type Value = ();

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("sequence of OnlineFlagItem objects")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
                while seq
                    .next_element_seed(CompactFlagItemSeed {
                        builder: self.builder,
                        scratch: self.scratch,
                    })?
                    .is_some()
                {}
                Ok(())
            }
        }

        deserializer.deserialize_seq(SeqVisitor {
            builder: self.builder,
            scratch: self.scratch,
        })
    }
}

enum CacheEnvelopeField {
    Version,
    TotalCount,
    Flags,
    Ignore,
}

impl<'de> Deserialize<'de> for CacheEnvelopeField {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct FieldVisitor;

        impl<'de> Visitor<'de> for FieldVisitor {
            type Value = CacheEnvelopeField;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("catalog cache field name")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<CacheEnvelopeField, E> {
                Ok(match v {
                    "version" => CacheEnvelopeField::Version,
                    "total_count" => CacheEnvelopeField::TotalCount,
                    "flags" => CacheEnvelopeField::Flags,
                    _ => CacheEnvelopeField::Ignore,
                })
            }
        }

        deserializer.deserialize_identifier(FieldVisitor)
    }
}

struct CompactCacheEnvelopeSeed {
    builder: CompactCatalogBuilder,
    scratch: FlagScratch,
}

impl<'de> DeserializeSeed<'de> for CompactCacheEnvelopeSeed {
    type Value = (CompactCatalogBuilder, bool);

    fn deserialize<D: serde::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<Self::Value, D::Error> {
        struct EnvelopeVisitor {
            builder: CompactCatalogBuilder,
            scratch: FlagScratch,
        }

        impl<'de> Visitor<'de> for EnvelopeVisitor {
            type Value = (CompactCatalogBuilder, bool);

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("FastFlagCatalogCache object")
            }

            fn visit_map<A: MapAccess<'de>>(
                mut self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut saw_flags = false;
                let mut saw_version = false;

                while let Some(field) = map.next_key::<CacheEnvelopeField>()? {
                    match field {
                        CacheEnvelopeField::Version => {
                            let _ = map.next_value::<u32>()?;
                            saw_version = true;
                        }
                        CacheEnvelopeField::TotalCount => {
                            let count = map.next_value::<usize>()?;
                            if count > self.builder.entries.capacity() && count <= 200_000 {
                                self.builder
                                    .entries
                                    .reserve(count.saturating_sub(self.builder.entries.len()));
                                self.builder
                                    .names
                                    .reserve(count.saturating_mul(36).saturating_sub(self.builder.names.len()));
                                self.builder
                                    .defaults
                                    .reserve(count.saturating_mul(6).saturating_sub(self.builder.defaults.len()));
                            }
                        }
                        CacheEnvelopeField::Flags => {
                            map.next_value_seed(CompactFlagSeqSeed {
                                builder: &mut self.builder,
                                scratch: &mut self.scratch,
                            })?;
                            saw_flags = true;
                        }
                        CacheEnvelopeField::Ignore => {
                            let _ = map.next_value::<de::IgnoredAny>()?;
                        }
                    }
                }

                Ok((self.builder, saw_flags && saw_version))
            }
        }

        deserializer.deserialize_map(EnvelopeVisitor {
            builder: self.builder,
            scratch: self.scratch,
        })
    }
}

#[allow(dead_code)]
impl CompactFlagCatalog {
    pub fn new() -> Self {
        Self {
            generation: next_catalog_generation(),
            names: String::new(),
            defaults: String::new(),
            desc_table: Vec::new(),
            entries: Vec::new(),
            overflow_defaults: Vec::new(),
            overflow_descs: Vec::new(),
            custom_types: Vec::new(),
        }
    }

    #[inline]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[inline]
    fn entry_name(&self, e: &CompactFlagEntry) -> &str {
        let start = e.name_off as usize;
        let end = start + e.name_len as usize;
        &self.names[start..end]
    }

    #[inline]
    fn entry_default(&self, e: &CompactFlagEntry) -> &str {
        if e.def_len == DEF_SENTINEL_LEN {
            if let Some(static_val) = decode_default_sentinel(e.def_off_or_tag) {
                static_val
            } else if e.def_off_or_tag >= DEF_TAG_OVERFLOW_BASE {
                self.overflow_defaults
                    .get((e.def_off_or_tag - DEF_TAG_OVERFLOW_BASE) as usize)
                    .map(String::as_str)
                    .unwrap_or("")
            } else {
                ""
            }
        } else {
            let start = e.def_off_or_tag as usize;
            let end = start + e.def_len as usize;
            &self.defaults[start..end]
        }
    }

    #[inline]
    fn entry_desc(&self, entry_idx: usize, e: &CompactFlagEntry) -> &str {
        if e.desc_idx == u16::MAX {
            let key = entry_idx as u32;
            self.overflow_descs
                .binary_search_by_key(&key, |(idx, _)| *idx)
                .ok()
                .and_then(|pos| self.overflow_descs.get(pos))
                .map(|(_, s)| s.as_str())
                .unwrap_or("")
        } else {
            self.desc_table
                .get(e.desc_idx as usize)
                .map(String::as_str)
                .unwrap_or("")
        }
    }

    #[inline]
    fn entry_type(&self, entry_idx: usize, e: &CompactFlagEntry) -> &str {
        let tag = unpack_type_tag(e.packed_meta);
        if let Some(s) = decode_static_type(tag) {
            s
        } else {
            let key = entry_idx as u32;
            self.custom_types
                .binary_search_by_key(&key, |(idx, _)| *idx)
                .ok()
                .and_then(|pos| self.custom_types.get(pos))
                .map(|(_, s)| s.as_str())
                .unwrap_or("String")
        }
    }

    pub fn get_view(&self, idx: usize) -> Option<CompactFlagView<'_>> {
        let e = self.entries.get(idx)?;
        Some(CompactFlagView {
            name: self.entry_name(e),
            category: unpack_category(e.packed_meta),
            scope: unpack_scope(e.packed_meta),
            description: self.entry_desc(idx, e),
            default_val_str: self.entry_default(e),
            flag_type: self.entry_type(idx, e),
        })
    }

    pub fn to_online_item(&self, idx: usize) -> Option<OnlineFlagItem> {
        self.get_view(idx).map(|v| v.to_online_item())
    }

    pub fn from_online_items(items: Vec<OnlineFlagItem>) -> Self {
        let mut builder = CompactCatalogBuilder::with_capacity(items.len());
        for item in &items {
            builder.push(
                &item.name,
                item.category,
                item.scope,
                &item.description,
                &item.default_val_str,
                &item.flag_type,
            );
        }
        builder.finish()
    }

    pub fn fallback_curated() -> Self {
        let mut builder = CompactCatalogBuilder::with_capacity(FlagCatalog::ALL_FLAGS.len());
        for f in FlagCatalog::ALL_FLAGS {
            let scope = DynamicFlagAggregator::classify_scope(f.name, true, false);
            builder.push(
                f.name,
                f.category,
                scope,
                f.description,
                f.default_val_str,
                f.flag_type,
            );
        }
        builder.finish()
    }

    /// Streams a cached FastFlag catalog JSON file directly into the compact arena
    /// using a 64 KB `BufReader` and zero-allocation-per-flag custom serde visitor.
    pub fn load_cache_from_path(path: &Path) -> Result<Self, String> {
        if !path.exists() {
            return Err(format!("Cache file does not exist: {}", path.display()));
        }
        let file = File::open(path)
            .map_err(|e| format!("Failed to open cache file: {}", e))?;
        let mut reader = BufReader::with_capacity(64 * 1024, file);

        let first_byte = match skip_bom_and_peek_first_non_ws(&mut reader)? {
            Some(b) => b,
            None => return Ok(Self::new()),
        };

        if first_byte == b'[' {
            let mut builder = CompactCatalogBuilder::with_capacity(128);
            let mut scratch = FlagScratch::default();
            let mut de = serde_json::Deserializer::from_reader(&mut reader);
            CompactFlagSeqSeed {
                builder: &mut builder,
                scratch: &mut scratch,
            }
            .deserialize(&mut de)
            .and_then(|()| de.end())
            .map_err(|e| format!("Failed to parse legacy array cache: {}", e))?;
            return Ok(builder.finish());
        }

        if first_byte != b'{' {
            return Err("Invalid JSON structure in cache".to_string());
        }

        let start_pos = reader.stream_position().unwrap_or(0);
        let parsed = {
            let seed = CompactCacheEnvelopeSeed {
                builder: CompactCatalogBuilder::with_capacity(0),
                scratch: FlagScratch::default(),
            };
            let mut de = serde_json::Deserializer::from_reader(&mut reader);
            seed.deserialize(&mut de).and_then(|v| de.end().map(|()| v))
        };
        if let Ok((builder, true)) = parsed {
            return Ok(builder.finish());
        }

        // Legacy fallback: rewind and parse applicationSettings or flat key-value JSON object
        reader
            .seek(SeekFrom::Start(start_pos))
            .map_err(|e| format!("Failed to rewind cache reader: {}", e))?;
        let val: Value = serde_json::from_reader(reader)
            .map_err(|e| format!("Failed to parse JSON from cache: {}", e))?;
        let items = parse_legacy_value_into_items(&val)?;
        Ok(Self::from_online_items(items))
    }

    pub fn load_cached() -> Option<Self> {
        let cache_file = OnlineFlagCatalog::cache_path();
        if let Ok(catalog) = Self::load_cache_from_path(&cache_file) {
            if !catalog.is_empty() {
                return Some(catalog);
            }
        }

        if !cfg!(test) && !crate::launcher::gpu_driver::is_test_harness_active() {
            let default_cache = OnlineFlagCatalog::default_local_cache_path();
            if default_cache != cache_file && default_cache.exists() {
                if let Ok(catalog) = Self::load_cache_from_path(&default_cache) {
                    if !catalog.is_empty() {
                        return Some(catalog);
                    }
                }
            }
        }

        None
    }

    pub fn fetch_and_cache() -> Result<Self, String> {
        let items = OnlineFlagCatalog::fetch_and_cache()?;
        Ok(Self::from_online_items(items))
    }

    /// Exact O(log N) case-insensitive lookup of a flag's `FlagScope`.
    /// When multiple case variants exist, `FlagScope::Studio` takes precedence.
    pub fn find_scope_by_name_ci(&self, key: &str) -> Option<FlagScope> {
        let idx = self.entries.partition_point(|e| {
            cmp_ascii_case_insensitive(self.entry_name(e), key) == Ordering::Less
        });
        let mut first_scope = None;
        for e in &self.entries[idx..] {
            if !self.entry_name(e).eq_ignore_ascii_case(key) {
                break;
            }
            let scope = unpack_scope(e.packed_meta);
            if scope == FlagScope::Studio {
                return Some(FlagScope::Studio);
            }
            if first_scope.is_none() {
                first_scope = Some(scope);
            }
        }
        first_scope
    }

    /// Exact O(log N) check for whether `key` (case-insensitive) has `FlagScope::Studio`.
    #[inline]
    pub fn has_studio_scope_ci(&self, key: &str) -> bool {
        self.find_scope_by_name_ci(key) == Some(FlagScope::Studio)
    }

    /// Approximate heap bytes currently owned by this compact catalog.
    pub fn approx_heap_bytes(&self) -> usize {
        self.names.capacity()
            + self.defaults.capacity()
            + self.entries.capacity() * std::mem::size_of::<CompactFlagEntry>()
            + self.desc_table.capacity() * std::mem::size_of::<String>()
            + self.desc_table.iter().map(|s| s.capacity()).sum::<usize>()
            + self.overflow_defaults.capacity() * std::mem::size_of::<String>()
            + self.overflow_defaults.iter().map(|s| s.capacity()).sum::<usize>()
            + self.overflow_descs.capacity() * std::mem::size_of::<(u32, String)>()
            + self.overflow_descs.iter().map(|(_, s)| s.capacity()).sum::<usize>()
            + self.custom_types.capacity() * std::mem::size_of::<(u32, String)>()
            + self.custom_types.iter().map(|(_, s)| s.capacity()).sum::<usize>()
    }
}

/// Filter state paired with `CompactFlagCatalog`.
/// Stores `filtered_indices: None` when unfiltered (0 bytes allocated for all 29,000+ rows)
/// and `Some(Vec<u32>)` when active filters narrow the result set.
#[derive(Debug, Clone, Default)]
pub struct CompactFastFlagFilterState {
    pub cached_query: String,
    pub cached_category: Option<FlagCategory>,
    pub cached_scope: Option<FlagScope>,
    pub cached_catalog_len: usize,
    pub cached_catalog_generation: u64,
    pub filtered_indices: Option<Vec<u32>>,
}

#[allow(dead_code)]
impl CompactFastFlagFilterState {
    pub fn update_if_needed(
        &mut self,
        catalog: &CompactFlagCatalog,
        query: &str,
        category: Option<FlagCategory>,
        scope: Option<FlagScope>,
    ) {
        let q_trimmed = query.trim();
        let query_changed = self.cached_query != q_trimmed;
        let category_changed = self.cached_category != category;
        let scope_changed = self.cached_scope != scope;
        let len_changed = self.cached_catalog_len != catalog.len();
        let gen_changed = self.cached_catalog_generation != catalog.generation();

        if !query_changed && !category_changed && !scope_changed && !len_changed && !gen_changed {
            return;
        }

        self.cached_query = q_trimmed.to_string();
        self.cached_category = category;
        self.cached_scope = scope;
        self.cached_catalog_len = catalog.len();
        self.cached_catalog_generation = catalog.generation();

        if catalog.is_empty() {
            self.filtered_indices = None;
            return;
        }

        let q = self.cached_query.as_str();
        let cat = self.cached_category;
        let scp = self.cached_scope;

        if q.is_empty() && cat.is_none() && scp.is_none() {
            // Unfiltered state represents 0..catalog.len() with zero heap allocation
            self.filtered_indices = None;
            return;
        }

        // Precompute description query hits once across the ~76 unique descriptions
        let desc_hits: Vec<bool> = if !q.is_empty() {
            catalog
                .desc_table
                .iter()
                .map(|d| contains_ignore_ascii_case(d, q))
                .collect()
        } else {
            Vec::new()
        };

        let mut out = Vec::new();
        for (idx, e) in catalog.entries.iter().enumerate() {
            if let Some(c) = cat {
                if unpack_category(e.packed_meta) != c {
                    continue;
                }
            }
            if let Some(s) = scp {
                if unpack_scope(e.packed_meta) != s {
                    continue;
                }
            }
            if !q.is_empty() {
                let name_hit = contains_ignore_ascii_case(catalog.entry_name(e), q);
                let desc_hit = if e.desc_idx == u16::MAX {
                    contains_ignore_ascii_case(catalog.entry_desc(idx, e), q)
                } else {
                    desc_hits.get(e.desc_idx as usize).copied().unwrap_or(false)
                };
                if !name_hit && !desc_hit {
                    continue;
                }
            }
            out.push(idx as u32);
        }
        self.filtered_indices = Some(out);
    }

    #[inline]
    pub fn match_count(&self) -> usize {
        match &self.filtered_indices {
            None => self.cached_catalog_len,
            Some(v) => v.len(),
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.match_count() == 0
    }

    #[inline]
    pub fn get_flag_index(&self, row_idx: usize) -> Option<usize> {
        match &self.filtered_indices {
            None => (row_idx < self.cached_catalog_len).then_some(row_idx),
            Some(v) => v.get(row_idx).map(|&i| i as usize),
        }
    }

    pub fn clear(&mut self) {
        self.cached_query.clear();
        self.cached_category = None;
        self.cached_scope = None;
        self.cached_catalog_len = 0;
        self.cached_catalog_generation = 0;
        self.filtered_indices = None;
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

    #[test]
    fn test_compact_catalog_entry_size_and_streaming_roundtrip() {
        assert_eq!(std::mem::size_of::<CompactFlagEntry>(), 16);

        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_compact_cat_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let big_default = "X".repeat(70_000);
        let items = vec![
            OnlineFlagItem {
                name: "zFlagLower".to_string(),
                category: FlagCategory::Debug,
                scope: FlagScope::Player,
                description: "Shared dynamic description".to_string(),
                default_val_str: "True".to_string(),
                flag_type: "Bool".to_string(),
            },
            OnlineFlagItem {
                name: "AAFlagUpper".to_string(),
                category: FlagCategory::Performance,
                scope: FlagScope::Shared,
                description: "Shared dynamic description".to_string(),
                default_val_str: "0".to_string(),
                flag_type: "Int".to_string(),
            },
            OnlineFlagItem {
                name: "FFlagCustomStudioToggle".to_string(),
                category: FlagCategory::Graphics,
                scope: FlagScope::Studio,
                description: "Custom studio toggle".to_string(),
                default_val_str: big_default.clone(),
                flag_type: "CustomType".to_string(),
            },
            OnlineFlagItem {
                name: "FFlagQuotedDefault".to_string(),
                category: FlagCategory::Audio,
                scope: FlagScope::Player,
                description: "Shared dynamic description".to_string(),
                default_val_str: "\"False\"".to_string(),
                flag_type: "Bool".to_string(),
            },
        ];

        let cache = FastFlagCatalogCache {
            version: 2,
            last_synced_utc: "2026-12-23T00:00:00Z".to_string(),
            total_count: items.len(),
            sources: vec!["PCDesktopClient".to_string(), "PCStudioApp".to_string()],
            flags: items.clone(),
        };
        let v2_path = temp_dir.join("v2.json");
        OnlineFlagCatalog::save_cache_to_path(&cache, &v2_path).unwrap();

        let compact = CompactFlagCatalog::load_cache_from_path(&v2_path).expect("stream v2 cache");
        assert_eq!(compact.len(), 4);
        // Descriptions deduplicated to 2 unique strings
        assert_eq!(compact.desc_table.len(), 2);

        // Entries sorted case-insensitively: AAFlagUpper, FFlagCustomStudioToggle, FFlagQuotedDefault, zFlagLower
        assert_eq!(compact.get_view(0).unwrap().name, "AAFlagUpper");
        assert_eq!(compact.get_view(1).unwrap().name, "FFlagCustomStudioToggle");
        assert_eq!(compact.get_view(1).unwrap().default_val_str, big_default);
        assert_eq!(compact.get_view(1).unwrap().flag_type, "CustomType");
        assert_eq!(compact.get_view(2).unwrap().name, "FFlagQuotedDefault");
        assert_eq!(compact.get_view(2).unwrap().default_val_str, "\"False\"");
        assert_eq!(compact.get_view(3).unwrap().name, "zFlagLower");

        // O(log N) case-insensitive scope lookups
        assert_eq!(compact.find_scope_by_name_ci("fflagcustomstudiotoggle"), Some(FlagScope::Studio));
        assert_eq!(compact.find_scope_by_name_ci("FFLAGCUSTOMSTUDIOTOGGLE"), Some(FlagScope::Studio));
        assert!(compact.has_studio_scope_ci("fflagCUSTOMstudioTOGGLE"));
        assert_eq!(compact.find_scope_by_name_ci("aaflagupper"), Some(FlagScope::Shared));
        assert_eq!(compact.find_scope_by_name_ci("ZFLAGLOWER"), Some(FlagScope::Player));
        assert_eq!(compact.find_scope_by_name_ci("DoesNotExist"), None);

        // Legacy v1 array without scope field + UTF-8 BOM
        let v1_path = temp_dir.join("v1_bom.json");
        let mut bom_bytes = vec![0xEF, 0xBB, 0xBF];
        bom_bytes.extend_from_slice(
            br#"[{"name":"FFlagLegacyOne","category":"Graphics","description":"Legacy","default_val_str":"True","flag_type":"Bool"}]"#,
        );
        fs::write(&v1_path, &bom_bytes).unwrap();
        let compact_v1 = CompactFlagCatalog::load_cache_from_path(&v1_path).expect("stream v1 bom");
        assert_eq!(compact_v1.len(), 1);
        assert_eq!(compact_v1.get_view(0).unwrap().scope, FlagScope::Shared);

        // Legacy flat dict fallback
        let flat_path = temp_dir.join("flat.json");
        fs::write(&flat_path, br#"{"FFlagStudioFlatTest": "True", "DFIntFlatNum": 120}"#).unwrap();
        let compact_flat = CompactFlagCatalog::load_cache_from_path(&flat_path).expect("stream flat");
        assert!(compact_flat.has_studio_scope_ci("fflagstudioflattest"));

        // Empty / corrupt handling
        let empty_path = temp_dir.join("empty.json");
        fs::write(&empty_path, b"   \r\n ").unwrap();
        assert!(CompactFlagCatalog::load_cache_from_path(&empty_path).unwrap().is_empty());

        let corrupt_path = temp_dir.join("corrupt.json");
        fs::write(&corrupt_path, b"{ broken").unwrap();
        assert!(CompactFlagCatalog::load_cache_from_path(&corrupt_path).is_err());

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_compact_filter_state_zero_alloc_unfiltered_and_parity() {
        let curated_vec = OnlineFlagCatalog::fallback_curated();
        let compact = CompactFlagCatalog::from_online_items(curated_vec.clone());

        let mut legacy_filter = FastFlagFilterState::default();
        let mut compact_filter = CompactFastFlagFilterState::default();

        // Unfiltered: None -> 0 bytes allocated for indices
        compact_filter.update_if_needed(&compact, "", None, None);
        assert!(compact_filter.filtered_indices.is_none());
        assert_eq!(compact_filter.match_count(), compact.len());
        assert_eq!(compact_filter.get_flag_index(0), Some(0));
        assert_eq!(compact_filter.get_flag_index(compact.len()), None);

        // Filtered queries must match exact same flag name sets as legacy FastFlagFilterState
        for (q, cat, scope) in [
            ("fps", None, None),
            ("Vulkan", Some(FlagCategory::Graphics), None),
            ("", None, Some(FlagScope::Player)),
            ("shader", None, None),
            ("NoSuchFlagZZZ", None, None),
        ] {
            legacy_filter.update_if_needed(&curated_vec, q, cat, scope);
            compact_filter.update_if_needed(&compact, q, cat, scope);

            let mut legacy_names: Vec<String> = legacy_filter
                .matching_indices
                .iter()
                .map(|&i| curated_vec[i].name.clone())
                .collect();
            legacy_names.sort();

            let mut compact_names: Vec<String> = (0..compact_filter.match_count())
                .map(|row| {
                    let idx = compact_filter.get_flag_index(row).unwrap();
                    compact.get_view(idx).unwrap().name.to_string()
                })
                .collect();
            compact_names.sort();

            assert_eq!(
                compact_names, legacy_names,
                "Parity mismatch for query={:?}, cat={:?}, scope={:?}",
                q, cat, scope
            );
        }
    }

    #[test]
    fn test_shared_agent_reused_across_calls() {
        let a1 = DynamicFlagAggregator::create_agent().expect("agent 1");
        let a2 = DynamicFlagAggregator::create_agent().expect("agent 2");
        let _ = (a1, a2);
    }

    #[test]
    fn test_catalog_hardening_parsed_default_allowlist_cache_guard_and_generation() {
        // 1. FString defaults stay Value::String without JSON coercion of "true"/"123"/"null"
        let str_item = OnlineFlagItem {
            name: "FStringSampleMode".to_string(),
            category: FlagCategory::Debug,
            scope: FlagScope::Shared,
            description: "String flag".to_string(),
            default_val_str: "true".to_string(),
            flag_type: "String".to_string(),
        };
        assert_eq!(str_item.parsed_default(), Value::String("true".to_string()));

        let str_num_item = OnlineFlagItem {
            name: "DFStringNumericLabel".to_string(),
            category: FlagCategory::Debug,
            scope: FlagScope::Shared,
            description: "Numeric string flag".to_string(),
            default_val_str: "123".to_string(),
            flag_type: "String".to_string(),
        };
        assert_eq!(str_num_item.parsed_default(), Value::String("123".to_string()));

        let compact_str = CompactFlagCatalog::from_online_items(vec![str_item.clone(), str_num_item.clone()]);
        assert_eq!(compact_str.get_view(0).unwrap().parsed_default(), Value::String("123".to_string()));
        assert_eq!(compact_str.get_view(1).unwrap().parsed_default(), Value::String("true".to_string()));

        // 2. Allowlist classification: Hyperion-blocked prefixes beat ALL_FLAGS / fflagdebug,
        //    and EngineXmlBacked is strictly limited to DFIntTaskSchedulerTargetFps.
        assert_eq!(
            FlagCatalog::classify_allowlist_status("DFIntTaskSchedulerTargetFps"),
            AllowlistStatus::EngineXmlBacked
        );
        assert_eq!(
            FlagCatalog::classify_allowlist_status("FFlagDebugGraphicsPreferVulkan"),
            AllowlistStatus::HonoredLocal
        );
        for blocked in [
            "DFIntS2PhysicsSenderRate",
            "DFIntLargePacketQueueSizeCutoffMB",
            "DFIntRakNetLoopMs",
            "DFIntDataSenderRate",
            "DFIntClientPacketMaxDelayMs",
            "DFIntMaxAcceptableUpdateDelay",
            "DFIntWaitOnRecvFromLoopEndedMS",
            "DFIntMaxPhysicsTimeStepHz",
            "FFlagDebugDisableTelemetry",
            "DFIntRobloxTelemetryBatchedReporterTimerIntervalMs",
        ] {
            assert_eq!(
                FlagCatalog::classify_allowlist_status(blocked),
                AllowlistStatus::MayBeDroppedByAllowlist,
                "Expected {} to be classified MayBeDroppedByAllowlist",
                blocked
            );
        }

        // 3. Case-insensitive is_boolean_flag
        assert!(FlagCatalog::is_boolean_flag("fflagdisablepostfx"));

        // 4. find_online_flag_scope_ci mixed-case Studio precedence on >256 ASCII-sorted slice
        let mut big_sorted: Vec<OnlineFlagItem> = (0..300)
            .map(|i| OnlineFlagItem {
                name: format!("FFlagBulk{:04}", i),
                category: FlagCategory::Debug,
                scope: FlagScope::Player,
                description: "d".to_string(),
                default_val_str: "False".to_string(),
                flag_type: "Bool".to_string(),
            })
            .collect();
        big_sorted.push(OnlineFlagItem {
            name: "FFlagMixedCaseTest".to_string(),
            category: FlagCategory::Debug,
            scope: FlagScope::Player,
            description: "player".to_string(),
            default_val_str: "False".to_string(),
            flag_type: "Bool".to_string(),
        });
        big_sorted.push(OnlineFlagItem {
            name: "fflagmixedcasetest".to_string(),
            category: FlagCategory::Debug,
            scope: FlagScope::Studio,
            description: "studio".to_string(),
            default_val_str: "True".to_string(),
            flag_type: "Bool".to_string(),
        });
        big_sorted.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(
            find_online_flag_scope_ci(&big_sorted, "FFlagMixedCaseTest"),
            Some(FlagScope::Studio)
        );

        // 5. CompactCatalogBuilder handles multiple empty names with distinct custom types cleanly
        let empty_named = vec![
            OnlineFlagItem {
                name: String::new(),
                category: FlagCategory::Debug,
                scope: FlagScope::Player,
                description: "first".to_string(),
                default_val_str: "1".to_string(),
                flag_type: "CustomA".to_string(),
            },
            OnlineFlagItem {
                name: String::new(),
                category: FlagCategory::Debug,
                scope: FlagScope::Studio,
                description: "second".to_string(),
                default_val_str: "2".to_string(),
                flag_type: "CustomB".to_string(),
            },
        ];
        let compact_empty = CompactFlagCatalog::from_online_items(empty_named);
        assert_eq!(compact_empty.get_view(0).unwrap().flag_type, "CustomA");
        assert_eq!(compact_empty.get_view(1).unwrap().flag_type, "CustomB");

        // 6. Equal-length catalog replacement invalidates filter state cleanly
        let cat_a = CompactFlagCatalog::from_online_items(vec![str_item.clone()]);
        let cat_b = CompactFlagCatalog::from_online_items(vec![str_num_item.clone()]);
        let mut cfilter = CompactFastFlagFilterState::default();
        cfilter.update_if_needed(&cat_a, "Sample", None, None);
        assert_eq!(cfilter.match_count(), 1);
        cfilter.update_if_needed(&cat_b, "Sample", None, None);
        assert_eq!(cfilter.match_count(), 0);

        let slice_a = vec![str_item];
        let slice_b = vec![str_num_item];
        let mut lfilter = FastFlagFilterState::default();
        lfilter.update_if_needed(&slice_a, "Sample", None, None);
        assert_eq!(lfilter.matching_indices.len(), 1);
        lfilter.update_if_needed(&slice_b, "Sample", None, None);
        assert_eq!(lfilter.matching_indices.len(), 0);

        // 7. Cache persistence guard requires both core sources & >= 50% existing entry count
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_cat_persist_guard_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();
        let existing_path = temp_dir.join("cache.json");
        let existing_cache = FastFlagCatalogCache {
            version: 2,
            last_synced_utc: "2026-12-29T00:00:00Z".to_string(),
            total_count: 100,
            sources: vec!["PCDesktopClient".to_string(), "PCStudioApp".to_string()],
            flags: (0..100)
                .map(|i| OnlineFlagItem {
                    name: format!("FFlagExist{:03}", i),
                    category: FlagCategory::Debug,
                    scope: FlagScope::Shared,
                    description: "d".to_string(),
                    default_val_str: "False".to_string(),
                    flag_type: "Bool".to_string(),
                })
                .collect(),
        };
        OnlineFlagCatalog::save_cache_to_path(&existing_cache, &existing_path).unwrap();

        assert!(!OnlineFlagCatalog::should_persist_catalog_cache(
            100,
            &["PCDesktopClient".to_string()],
            &existing_path
        ));
        assert!(!OnlineFlagCatalog::should_persist_catalog_cache(
            49,
            &["PCDesktopClient".to_string(), "PCStudioApp".to_string()],
            &existing_path
        ));
        assert!(OnlineFlagCatalog::should_persist_catalog_cache(
            50,
            &["PCDesktopClient".to_string(), "PCStudioApp".to_string()],
            &existing_path
        ));

        let _ = fs::remove_dir_all(&temp_dir);
    }
}


