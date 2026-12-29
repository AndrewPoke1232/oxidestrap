//! Smart Hardware-Aware 1-Click FPS Maximizer (`SmartFpsOptimizer`)
//!
//! Inspects real PC hardware components (CPU model, logical thread count, AVX2/SSE SIMD tier,
//! physical RAM via `GlobalMemoryStatusEx`, GPU model & dedicated VRAM from the Windows Display
//! Class registry, and connected monitor refresh rate `Hz`) to unlock and maximize Roblox FPS
//! intelligently without thermal-throttling weak laptops, forcing unstable APIs on integrated
//! graphics, or locking the player's in-game Roblox Graphics Quality slider (1-10).

use crate::config::{
    AppConfig, GpuLowLatencyMode, LightingTech, MsaaLevel, NetworkPredictionMode, PhysicsSendRate,
    RenderingApi, SmartFpsBackup, TextureQuality, UNLIMITED_FPS,
};
use crate::fastflags::manager::{FastFlagManager, NetworkBoostProfile};
use crate::launcher::cpu_features::CpuFeatures;
use crate::launcher::display::DisplayManager;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardwarePerfTier {
    /// Entry-level PC or Laptop with Integrated Graphics / <=4 Threads / <=6 GB RAM
    EntryOrIntegrated,
    /// Mid-Range Gaming PC or Modern Laptop (Dedicated 2-5 GB GPU or Strong Multi-Core APU)
    MidRangeGaming,
    /// High-Performance Gaming PC (Dedicated 6+ GB GPU, 8+ Threads, 16+ GB RAM)
    HighPerformanceGaming,
    /// High-End / Esports Gaming Rig (Dedicated 8+ GB GPU, 12+ Threads, 16+ GB RAM)
    EnthusiastUncapped,
}

impl HardwarePerfTier {
    pub fn display_name(&self) -> &'static str {
        match self {
            HardwarePerfTier::EntryOrIntegrated => "Entry / Integrated Graphics Profile",
            HardwarePerfTier::MidRangeGaming => "Balanced Mid-Range Gaming Profile",
            HardwarePerfTier::HighPerformanceGaming => "High-Performance Gaming Profile",
            HardwarePerfTier::EnthusiastUncapped => "High-End / Esports Uncapped Profile",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HardwareFpsSpecs {
    pub cpu_brand: String,
    pub cpu_threads: u32,
    pub has_avx2: bool,
    pub total_ram_mb: u64,
    pub avail_ram_mb: u64,
    pub gpu_name: String,
    pub gpu_vram_mb: u32,
    pub gpu_is_dedicated: bool,
    pub gpu_vendor: String,
    pub max_monitor_hz: u32,
    pub gpu_vendor_id: u32,
    pub gpu_device_id: u32,
    pub vulkan_api_major: u32,
    pub vulkan_api_minor: u32,
    pub vulkan_hw_verified: bool,
    pub recommended_api: RenderingApi,
    pub recommended_api_reason: String,
}

impl Default for HardwareFpsSpecs {
    fn default() -> Self {
        Self {
            cpu_brand: "x86/x64 Processor".to_string(),
            cpu_threads: 4,
            has_avx2: false,
            total_ram_mb: 8192,
            avail_ram_mb: 4096,
            gpu_name: "Standard Windows Graphics Adapter".to_string(),
            gpu_vram_mb: 0,
            gpu_is_dedicated: false,
            gpu_vendor: "Generic".to_string(),
            max_monitor_hz: 60,
            gpu_vendor_id: 0,
            gpu_device_id: 0,
            vulkan_api_major: 0,
            vulkan_api_minor: 0,
            vulkan_hw_verified: false,
            recommended_api: RenderingApi::Direct3D11,
            recommended_api_reason: String::new(),
        }
    }
}

impl HardwareFpsSpecs {
    pub fn total_ram_gb_rounded(&self) -> u32 {
        ((self.total_ram_mb as f64 / 1024.0).round() as u32).max(1)
    }

    pub fn gpu_vram_label(&self) -> String {
        if self.gpu_vram_mb >= 1024 {
            let gb = (self.gpu_vram_mb as f64 / 1024.0).round() as u32;
            format!("{} GB VRAM", gb.max(1))
        } else if self.gpu_vram_mb > 0 {
            format!("{} MB VRAM", self.gpu_vram_mb)
        } else if self.gpu_is_dedicated {
            "Dedicated GPU".to_string()
        } else {
            "Shared System Memory".to_string()
        }
    }

    pub fn hardware_summary_line(&self) -> String {
        format!(
            "CPU: {} ({} Threads) | RAM: {} GB | GPU: {} ({}) | Display: {} Hz",
            sanitize_ascii(&self.cpu_brand),
            self.cpu_threads,
            self.total_ram_gb_rounded(),
            sanitize_ascii(&self.gpu_name),
            self.gpu_vram_label(),
            self.max_monitor_hz
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmartFpsMode {
    /// Unified 1-Click Max FPS + Lowest Latency preset: Uncapped (9999) + Vulkan (with safe D3D11 fallback)
    /// + Disable Roblox Crash Handler + all OS/CPU/Timer/Memory/Power/GameMode/GPU/Input/Network optimizations
    /// with 100% native visuals preserved and 1-click Undo.
    UnifiedMaxFpsVulkan,
    /// Unlocks FPS + OS/CPU/Timer/Memory/Power/3-Vendor-GPU acceleration with ZERO visual downgrades.
    LosslessZeroDowngrade,
    /// Minimizes click-to-photon input lag with VRR/zero-saturation headroom cap, GPU Ultra Low Latency,
    /// session 1:1 mouse linearity, FSO compat cleanup, and 60Hz/LowLatency net replication (0 visual downgrades).
    UltraLowInputLag,
    /// Legacy hardware-tiered Smart Unlock (may disable MSAA, Post-FX, or 3D Grass on weaker GPUs).
    BalancedHardwareAuto,
}

/// Returns `true` when `gpu_name` identifies a software-only or virtual fallback display adapter
/// incapable of hardware-accelerated Vulkan.
pub fn is_software_only_gpu_name(gpu_name: &str) -> bool {
    let lower = gpu_name.to_ascii_lowercase();
    lower.contains("microsoft basic")
        || lower.contains("remote display")
        || lower.contains("hyper-v video")
        || lower.contains("llvmpipe")
        || lower.contains("lavapipe")
        || lower.contains("swiftshader")
        || lower.contains("vmware")
        || lower.contains("virtualbox")
        || lower.contains("paravirtual")
}

/// Pure deterministic Vulkan runtime eligibility check (unit-testable without touching host DLLs).
#[allow(dead_code)]
pub fn vulkan_runtime_supported_for_specs(specs: &HardwareFpsSpecs, vulkan_dll_present: bool) -> bool {
    vulkan_dll_present && !is_software_only_gpu_name(&specs.gpu_name)
}

/// Probes whether the current machine has a hardware GPU adapter and a local `vulkan-1.dll` ICD loader.
#[allow(dead_code)]
pub fn probe_vulkan_runtime_available(specs: &HardwareFpsSpecs) -> bool {
    if is_software_only_gpu_name(&specs.gpu_name) {
        return false;
    }
    if cfg!(test) || crate::launcher::gpu_driver::is_test_harness_active() {
        return true;
    }
    if specs.vulkan_hw_verified {
        return true;
    }
    #[cfg(windows)]
    {
        let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
        let vk_dll = std::path::PathBuf::from(sys_root)
            .join("System32")
            .join("vulkan-1.dll");
        vulkan_runtime_supported_for_specs(specs, vk_dll.is_file())
    }
    #[cfg(not(windows))]
    {
        true
    }
}

fn leading_u32(tok: &str) -> Option<u32> {
    let digits: String = tok.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        None
    } else {
        digits.parse::<u32>().ok()
    }
}

fn gpu_alnum_tokens(lower: &str) -> Vec<&str> {
    lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect()
}

fn is_modern_vulkan_nvidia_gpu(lower: &str) -> bool {
    let tokens = gpu_alnum_tokens(lower);
    // Explicitly exclude legacy mobile MX / entry GT lines
    if tokens.iter().any(|&t| {
        t == "gt" || (t.starts_with("mx") && t.len() >= 4 && t[2..].chars().next().map_or(false, |c| c.is_ascii_digit()))
    }) {
        return false;
    }
    // Any NVIDIA RTX (20/30/40/50 series or Turing+ Workstation RTX)
    for (idx, &tok) in tokens.iter().enumerate() {
        if tok == "rtx" {
            let next_ok = tokens.get(idx + 1).map_or(true, |&n| {
                n.starts_with('a')
                    || leading_u32(n).map_or(true, |num| num >= 2000)
            });
            if next_ok {
                return true;
            }
        } else if let Some(rest) = tok.strip_prefix("rtx") {
            if leading_u32(rest).map_or(false, |num| num >= 2000) {
                return true;
            }
        }
    }
    // NVIDIA Turing GTX 16xx series (1630/1650/1660/Super/Ti) - excludes GTX 6xx/7xx/9xx/10xx
    for (idx, &tok) in tokens.iter().enumerate() {
        if tok == "gtx" {
            if let Some(num) = tokens.get(idx + 1).and_then(|n| leading_u32(n)) {
                if (1600..=1699).contains(&num) {
                    return true;
                }
            }
        } else if let Some(rest) = tok.strip_prefix("gtx") {
            if let Some(num) = leading_u32(rest) {
                if (1600..=1699).contains(&num) {
                    return true;
                }
            }
        }
    }
    false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AmdVulkanClass {
    ModernRxDiscrete,
    ModernRdnaIgpu,
    LegacyOrOther,
}

fn classify_amd_vulkan_gpu(lower: &str) -> AmdVulkanClass {
    let tokens = gpu_alnum_tokens(lower);
    const RDNA_IGPUS: &[&str] = &["660m", "680m", "740m", "760m", "780m", "880m", "890m"];
    if tokens.iter().any(|t| RDNA_IGPUS.contains(t)) {
        return AmdVulkanClass::ModernRdnaIgpu;
    }
    for (idx, &tok) in tokens.iter().enumerate() {
        let model = if tok == "rx" {
            tokens.get(idx + 1).and_then(|n| leading_u32(n))
        } else if let Some(rest) = tok.strip_prefix("rx") {
            leading_u32(rest)
        } else {
            None
        };
        if let Some(num) = model {
            // RDNA 1/2/3/4 discrete GPUs: RX 5000 / 6000 / 7000 / 8000 / 9000 series
            if (5000..=9999).contains(&num) {
                return AmdVulkanClass::ModernRxDiscrete;
            }
        }
    }
    AmdVulkanClass::LegacyOrOther
}

fn is_intel_arc_gpu(lower: &str) -> bool {
    let tokens = gpu_alnum_tokens(lower);
    tokens.iter().any(|&t| t == "arc")
}

/// Recommends the optimal Roblox rendering API (`Vulkan` vs `Direct3D11`) and a plain-English
/// explanation based on verified hardware GPU architecture, VRAM, and Vulkan ICD capabilities.
pub fn recommend_graphics_api_for_specs(specs: &HardwareFpsSpecs) -> (RenderingApi, String) {
    let lower = specs.gpu_name.to_ascii_lowercase();

    if is_software_only_gpu_name(&specs.gpu_name) || specs.gpu_vendor_id == 0x1414 {
        return (
            RenderingApi::Direct3D11,
            "DirectX 11 recommended: software or virtual display adapter detected (hardware Vulkan unavailable).".to_string(),
        );
    }

    if !specs.vulkan_hw_verified {
        return (
            RenderingApi::Direct3D11,
            "DirectX 11 recommended: no verified hardware Vulkan 1.2+ driver/ICD detected.".to_string(),
        );
    }

    let has_vk_1_2 = specs.vulkan_api_major > 1
        || (specs.vulkan_api_major == 1 && specs.vulkan_api_minor >= 2);
    let has_vk_1_3 = specs.vulkan_api_major > 1
        || (specs.vulkan_api_major == 1 && specs.vulkan_api_minor >= 3);

    if !has_vk_1_2 {
        return (
            RenderingApi::Direct3D11,
            format!(
                "DirectX 11 recommended: detected Vulkan {}.{} is below Vulkan 1.2.",
                specs.vulkan_api_major, specs.vulkan_api_minor
            ),
        );
    }

    let is_nvidia = specs.gpu_vendor_id == 0x10DE
        || lower.contains("nvidia")
        || lower.contains("geforce")
        || lower.contains("rtx")
        || lower.contains("gtx");
    let is_amd = specs.gpu_vendor_id == 0x1002
        || specs.gpu_vendor_id == 0x1022
        || lower.contains("amd")
        || lower.contains("radeon");
    let is_intel = specs.gpu_vendor_id == 0x8086
        || lower.contains("intel")
        || lower.contains("iris")
        || is_intel_arc_gpu(&lower);

    if is_nvidia {
        if !is_modern_vulkan_nvidia_gpu(&lower) {
            return (
                RenderingApi::Direct3D11,
                "DirectX 11 recommended: legacy NVIDIA GTX/GT/MX GPU runs with higher stability and frame pacing on DirectX 11.".to_string(),
            );
        }
        // Allow 3840 MB threshold to account for DXGI BIOS framebuffer carveout on real 4 GB (4096 MB) cards
        if specs.gpu_vram_mb < 3840 {
            let reason = if specs.gpu_vram_mb < 2048 {
                "DirectX 11 recommended: GPU reports under 2 GB VRAM (DirectX 11 has lower memory overhead)."
            } else {
                "DirectX 11 recommended: NVIDIA GPU has under 4 GB VRAM (DirectX 11 avoids Vulkan VRAM pressure)."
            };
            return (RenderingApi::Direct3D11, reason.to_string());
        }
        return (
            RenderingApi::Vulkan,
            format!(
                "Vulkan recommended: modern NVIDIA GPU with verified hardware Vulkan {}.{} and {}.",
                specs.vulkan_api_major,
                specs.vulkan_api_minor,
                specs.gpu_vram_label()
            ),
        );
    }

    if is_amd {
        match classify_amd_vulkan_gpu(&lower) {
            AmdVulkanClass::ModernRxDiscrete => {
                if specs.gpu_vram_mb > 0 && specs.gpu_vram_mb < 2048 {
                    return (
                        RenderingApi::Direct3D11,
                        "DirectX 11 recommended: GPU reports under 2 GB VRAM.".to_string(),
                    );
                }
                return (
                    RenderingApi::Vulkan,
                    format!(
                        "Vulkan recommended: modern AMD RDNA discrete GPU with verified hardware Vulkan {}.{}.",
                        specs.vulkan_api_major, specs.vulkan_api_minor
                    ),
                );
            }
            AmdVulkanClass::ModernRdnaIgpu => {
                if has_vk_1_3 {
                    return (
                        RenderingApi::Vulkan,
                        format!(
                            "Vulkan recommended: modern AMD RDNA integrated GPU with verified hardware Vulkan {}.{}.",
                            specs.vulkan_api_major, specs.vulkan_api_minor
                        ),
                    );
                }
                return (
                    RenderingApi::Direct3D11,
                    format!(
                        "DirectX 11 recommended: AMD RDNA integrated GPU needs Vulkan 1.3+ (found {}.{}).",
                        specs.vulkan_api_major, specs.vulkan_api_minor
                    ),
                );
            }
            AmdVulkanClass::LegacyOrOther => {
                return (
                    RenderingApi::Direct3D11,
                    "DirectX 11 recommended: legacy AMD GCN/Polaris/Vega GPU delivers better stability on DirectX 11.".to_string(),
                );
            }
        }
    }

    if is_intel {
        if is_intel_arc_gpu(&lower) {
            if has_vk_1_3 {
                return (
                    RenderingApi::Vulkan,
                    format!(
                        "Vulkan recommended: Intel Arc GPU with verified hardware Vulkan {}.{}.",
                        specs.vulkan_api_major, specs.vulkan_api_minor
                    ),
                );
            }
            return (
                RenderingApi::Direct3D11,
                format!(
                    "DirectX 11 recommended: Intel Arc GPU needs Vulkan 1.3+ (found {}.{}).",
                    specs.vulkan_api_major, specs.vulkan_api_minor
                ),
            );
        }
        return (
            RenderingApi::Direct3D11,
            "DirectX 11 recommended: Intel HD/UHD/Iris integrated GPU performs more reliably on DirectX 11.".to_string(),
        );
    }

    if specs.gpu_vram_mb < 2048 {
        return (
            RenderingApi::Direct3D11,
            "DirectX 11 recommended: adapter reports under 2 GB VRAM.".to_string(),
        );
    }

    (
        RenderingApi::Direct3D11,
        "DirectX 11 recommended: unrecognized GPU vendor defaults to DirectX 11 for maximum compatibility.".to_string(),
    )
}

/// Computes a deterministic VRR / zero-saturation headroom FPS cap below the display's max Hz
/// (`Hz - max(3, round(Hz * 0.035))`, clamped `>= 57`) so the GPU stays below 99% saturation
/// and inside the VRR window without hitting the DWM/VSync ceiling.
pub fn compute_vrr_low_latency_cap(max_monitor_hz: u32) -> u32 {
    let hz = max_monitor_hz.max(60);
    let margin = ((hz as f64 * 0.035).round() as u32).max(3);
    hz.saturating_sub(margin).max(57)
}

/// Computes the deterministic zero-saturation target FPS for `SmartFpsMode::UltraLowInputLag`:
/// - Displays >= 100 Hz: exact VRR headroom floor (`compute_vrr_low_latency_cap(hz)`).
/// - Dedicated GPUs on 60-99 Hz displays: clean 2x refresh cap (`120-180 FPS`) cutting frame age
///   without pegging GPU to 100% queue saturation.
/// - Integrated GPUs on 60-99 Hz displays: VRR/zero-queue floor (`57-95 FPS`) keeping iGPU queue empty.
pub fn compute_ultra_low_latency_target_fps(specs: &HardwareFpsSpecs) -> u32 {
    let hz = specs.max_monitor_hz.max(60);
    if hz >= 100 {
        compute_vrr_low_latency_cap(hz)
    } else if specs.gpu_is_dedicated {
        (hz.saturating_mul(2)).clamp(120, 180)
    } else {
        compute_vrr_low_latency_cap(hz)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmartFpsPlan {
    pub tier: HardwarePerfTier,
    pub specs: HardwareFpsSpecs,
    pub target_fps: u32,
    pub rendering_api: RenderingApi,
    pub lighting_technology: LightingTech,
    pub texture_quality: TextureQuality,
    pub msaa_antialiasing: MsaaLevel,
    pub disable_post_fx: bool,
    pub disable_terrain_grass: bool,
    pub high_priority_process: bool,
    pub high_res_timer_enabled: bool,
    pub boost_profile: NetworkBoostProfile,
    pub plain_english_summary: String,
}

pub struct SmartFpsOptimizer;

fn sanitize_ascii(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if ch.is_ascii() && !ch.is_ascii_control() {
            out.push(ch);
        } else if ch == '\t' {
            out.push(' ');
        }
    }
    let collapsed: Vec<&str> = out.split_whitespace().collect();
    collapsed.join(" ")
}

impl SmartFpsOptimizer {
    /// Probes the current computer's real CPU, RAM, GPU, VRAM, Vulkan physical device, and Monitor Hz components.
    pub fn detect_hardware_specs() -> HardwareFpsSpecs {
        let cpu_features = CpuFeatures::detect();
        let cpu_threads = detect_logical_cores();
        let cpu_brand = query_cpu_brand_string();
        let (total_ram_mb, avail_ram_mb) = query_system_memory_mb();
        let max_monitor_hz = DisplayManager::get_max_refresh_rate().max(60);

        let (gpu_name, gpu_vram_mb, gpu_is_dedicated, gpu_vendor, gpu_vendor_id, gpu_device_id) =
            if let Some(dxgi) = probe_dxgi_best_gpu() {
                (
                    dxgi.name,
                    dxgi.vram_mb,
                    dxgi.is_dedicated,
                    dxgi.vendor,
                    dxgi.vendor_id,
                    dxgi.device_id,
                )
            } else {
                let (name, vram_mb, is_dedicated, vendor) = query_best_gpu_adapter();
                let vendor_id = infer_pci_vendor_id(&vendor, &name);
                (name, vram_mb, is_dedicated, vendor, vendor_id, 0)
            };

        let vk_probe = probe_vulkan_hardware_device(gpu_vendor_id, gpu_device_id);
        let mut specs = HardwareFpsSpecs {
            cpu_brand,
            cpu_threads,
            has_avx2: cpu_features.avx2,
            total_ram_mb,
            avail_ram_mb,
            gpu_name,
            gpu_vram_mb,
            gpu_is_dedicated,
            gpu_vendor,
            max_monitor_hz,
            gpu_vendor_id,
            gpu_device_id,
            vulkan_api_major: vk_probe.vulkan_api_major,
            vulkan_api_minor: vk_probe.vulkan_api_minor,
            vulkan_hw_verified: vk_probe.vulkan_verified_hw,
            recommended_api: RenderingApi::Direct3D11,
            recommended_api_reason: String::new(),
        };
        let (recommended_api, recommended_api_reason) = recommend_graphics_api_for_specs(&specs);
        specs.recommended_api = recommended_api;
        specs.recommended_api_reason = recommended_api_reason;
        specs
    }

    /// Classifies hardware components into a realistic performance tier and builds a smart FPS plan.
    /// Pure deterministic function so all hardware combinations can be verified in unit tests.
    pub fn compute_plan_for_specs(
        specs: &HardwareFpsSpecs,
        current_rendering_api: &RenderingApi,
    ) -> SmartFpsPlan {
        let hz = specs.max_monitor_hz.max(60);
        let ram_mb = specs.total_ram_mb;
        let threads = specs.cpu_threads;
        let vram_mb = specs.gpu_vram_mb;
        let is_dgpu = specs.gpu_is_dedicated;

        // Classify PC tier realistically from actual CPU, RAM, and GPU components
        let tier = if !is_dgpu || threads <= 4 || ram_mb < 7000 {
            // Exception: Modern 8+ thread APU with >=16 GB RAM and >=2 GB carved-out VRAM can run Mid-Range smoothly
            if !is_dgpu && threads >= 8 && ram_mb >= 15000 && vram_mb >= 2048 {
                HardwarePerfTier::MidRangeGaming
            } else {
                HardwarePerfTier::EntryOrIntegrated
            }
        } else if threads >= 12 && ram_mb >= 15000 && vram_mb >= 7500 {
            HardwarePerfTier::EnthusiastUncapped
        } else if threads >= 8 && ram_mb >= 14000 && vram_mb >= 5500 {
            HardwarePerfTier::HighPerformanceGaming
        } else {
            HardwarePerfTier::MidRangeGaming
        };

        // Preserve Vulkan only when user already chose Vulkan on a dedicated NVIDIA/AMD GPU;
        // otherwise select Direct3D 11 (paired with DXGI Independent Flip-Model tearing bypass)
        // for rock-solid driver stability across Intel, AMD, and NVIDIA.
        let keep_vulkan = *current_rendering_api == RenderingApi::Vulkan
            && is_dgpu
            && (specs.gpu_vendor == "NVIDIA" || specs.gpu_vendor == "AMD");
        let chosen_api = if keep_vulkan {
            RenderingApi::Vulkan
        } else {
            RenderingApi::Direct3D11
        };

        match tier {
            HardwarePerfTier::EntryOrIntegrated => {
                // Smart FPS ceiling: unlocks above 60 FPS (120-165 FPS matched to monitor Hz)
                // without pegging laptop VRMs/iGPUs at 9999 FPS and causing thermal throttling drops.
                let smart_fps = (hz.saturating_mul(2)).clamp(120, 165);
                let tex = if ram_mb <= 8500 || (vram_mb > 0 && vram_mb < 1536) {
                    TextureQuality::Low
                } else {
                    TextureQuality::Medium
                };
                let lighting = if ram_mb <= 8500 || vram_mb < 1536 {
                    LightingTech::Voxel
                } else {
                    LightingTech::Default
                };
                let summary = format!(
                    "{}: Unlocked FPS to {} FPS (matched to your {} Hz screen without overheating), enabled Direct3D 11 Fast Flip-Model, turned off heavy MSAA/Post-FX/3D Grass for smooth integrated GPU framerates, and enabled Anti-Stutter Frame Pacing. Your in-game Roblox Graphics slider stays unlocked!",
                    tier.display_name(),
                    smart_fps,
                    hz
                );
                SmartFpsPlan {
                    tier,
                    specs: specs.clone(),
                    target_fps: smart_fps,
                    rendering_api: RenderingApi::Direct3D11,
                    lighting_technology: lighting,
                    texture_quality: tex,
                    msaa_antialiasing: MsaaLevel::Off,
                    disable_post_fx: true,
                    disable_terrain_grass: true,
                    high_priority_process: true,
                    high_res_timer_enabled: true,
                    boost_profile: NetworkBoostProfile::SmoothAntiJitter,
                    plain_english_summary: summary,
                }
            }
            HardwarePerfTier::MidRangeGaming => {
                let smart_fps = (hz.saturating_mul(2)).clamp(180, 240);
                let tex = if vram_mb > 0 && vram_mb < 3800 {
                    TextureQuality::Medium
                } else {
                    TextureQuality::Default
                };
                let summary = format!(
                    "{}: Unlocked FPS to {} FPS for your {} Hz display, enabled Fast Flip-Model VSync bypass, turned off costly MSAA/Post-FX/3D Grass while keeping crisp textures & in-game Graphics slider control, and applied 18 Low-Latency Engine Tweaks.",
                    tier.display_name(),
                    smart_fps,
                    hz
                );
                SmartFpsPlan {
                    tier,
                    specs: specs.clone(),
                    target_fps: smart_fps,
                    rendering_api: chosen_api,
                    lighting_technology: LightingTech::Default,
                    texture_quality: tex,
                    msaa_antialiasing: MsaaLevel::Off,
                    disable_post_fx: true,
                    disable_terrain_grass: true,
                    high_priority_process: true,
                    high_res_timer_enabled: true,
                    boost_profile: NetworkBoostProfile::CompetitiveHitReg,
                    plain_english_summary: summary,
                }
            }
            HardwarePerfTier::HighPerformanceGaming => {
                let smart_fps = if hz >= 200 {
                    UNLIMITED_FPS
                } else {
                    (hz.saturating_mul(2)).max(360)
                };
                let fps_label = if smart_fps >= UNLIMITED_FPS {
                    "Uncapped (Max Throughput)".to_string()
                } else {
                    format!("{} FPS", smart_fps)
                };
                let summary = format!(
                    "{}: Unlocked FPS to {} for ultra-low input lag on your {} Hz monitor, synced GPU Fast Flip-Model presentation, disabled MSAA & 3D Grass overhead while keeping 100% full visual quality & Post-FX, and applied 18 Competitive Engine Tweaks.",
                    tier.display_name(),
                    fps_label,
                    hz
                );
                SmartFpsPlan {
                    tier,
                    specs: specs.clone(),
                    target_fps: smart_fps,
                    rendering_api: chosen_api,
                    lighting_technology: LightingTech::Default,
                    texture_quality: TextureQuality::Default,
                    msaa_antialiasing: MsaaLevel::Off,
                    disable_post_fx: false,
                    disable_terrain_grass: true,
                    high_priority_process: true,
                    high_res_timer_enabled: true,
                    boost_profile: NetworkBoostProfile::CompetitiveHitReg,
                    plain_english_summary: summary,
                }
            }
            HardwarePerfTier::EnthusiastUncapped => {
                let summary = format!(
                    "{}: Fully unlocked FPS (Uncapped) for your high-end GPU & {} Hz display, synced GPU VSync-Off + DXGI Fast Flip-Model, disabled unnecessary MSAA while keeping 100% native Graphics, Lighting & Post-FX, and applied 28 Max-Responsiveness Engine Tweaks + 1.0ms Timer.",
                    tier.display_name(),
                    hz
                );
                SmartFpsPlan {
                    tier,
                    specs: specs.clone(),
                    target_fps: UNLIMITED_FPS,
                    rendering_api: chosen_api,
                    lighting_technology: LightingTech::Default,
                    texture_quality: TextureQuality::Default,
                    msaa_antialiasing: MsaaLevel::Off,
                    disable_post_fx: false,
                    disable_terrain_grass: false,
                    high_priority_process: true,
                    high_res_timer_enabled: true,
                    boost_profile: NetworkBoostProfile::MaxResponsiveness,
                    plain_english_summary: summary,
                }
            }
        }
    }

    /// Computes a 100% Zero-Downgrade FPS plan: unlocks hardware-safe FPS, enables full OS/CPU/Timer/
    /// Memory/Power/3-Vendor-GPU acceleration and lossless engine networking/telemetry tweaks, while
    /// preserving every visual/graphics/rendering choice in `config` completely untouched.
    pub fn compute_lossless_plan_for_specs(
        specs: &HardwareFpsSpecs,
        config: &AppConfig,
    ) -> SmartFpsPlan {
        let base = Self::compute_plan_for_specs(specs, &config.rendering_api);
        let hz = specs.max_monitor_hz.max(60);
        let fps_label = if base.target_fps >= UNLIMITED_FPS {
            "Uncapped (Max Throughput)".to_string()
        } else {
            format!("{} FPS", base.target_fps)
        };
        let summary = format!(
            "Zero-Downgrade {}: Unlocked {} for your {} Hz display with 100% native visuals preserved (Lighting, Textures, MSAA, Post-FX & Grass untouched), plus 0.5ms timer, P-core/X3D pinning, working-set protection, Best Performance power (AC), and 3-vendor GPU low-latency/max-perf sync.",
            base.tier.display_name(),
            fps_label,
            hz
        );
        SmartFpsPlan {
            tier: base.tier,
            specs: specs.clone(),
            target_fps: base.target_fps,
            rendering_api: config.rendering_api.clone(),
            lighting_technology: config.lighting_technology.clone(),
            texture_quality: config.texture_quality.clone(),
            msaa_antialiasing: config.msaa_antialiasing.clone(),
            disable_post_fx: config.disable_post_fx,
            disable_terrain_grass: config.disable_terrain_grass,
            high_priority_process: true,
            high_res_timer_enabled: true,
            boost_profile: base.boost_profile,
            plain_english_summary: summary,
        }
    }

    /// Runs live hardware detection and applies 100% Zero-Downgrade FPS & frametime acceleration
    /// without altering Lighting, Textures, MSAA, Post-FX, 3D Grass, or Rendering API.
    pub fn apply_lossless_maximize_fps(
        current_flags_json: &str,
        config: &mut AppConfig,
    ) -> Result<(SmartFpsPlan, String), String> {
        let specs = Self::detect_hardware_specs();
        Self::apply_lossless_maximize_fps_with_specs(current_flags_json, config, &specs)
    }

    /// Computes a deterministic Ultra-Low Input Lag plan with ZERO visual downgrades and LOWER
    /// GPU/CPU saturation: uses a VRR/zero-saturation headroom FPS cap, GPU Ultra Low Latency,
    /// 0.5ms timer, P-core/X3D pinning, working-set protection, session 1:1 mouse linearity,
    /// FSO compat cleanup, and 60Hz/LowLatency replication.
    pub fn compute_ultra_low_input_lag_plan_for_specs(
        specs: &HardwareFpsSpecs,
        config: &AppConfig,
    ) -> SmartFpsPlan {
        let base = Self::compute_plan_for_specs(specs, &config.rendering_api);
        let hz = specs.max_monitor_hz.max(60);
        let target_fps = compute_ultra_low_latency_target_fps(specs);
        let cap_note = if hz >= 100 {
            format!("{} FPS VRR headroom cap (-3.5% below {} Hz)", target_fps, hz)
        } else if specs.gpu_is_dedicated {
            format!("{} FPS low-queue headroom cap (2x {} Hz)", target_fps, hz)
        } else {
            format!("{} FPS zero-saturation iGPU cap ({} Hz)", target_fps, hz)
        };
        let summary = format!(
            "Ultra-Low Input Lag: {} with 100% native visuals preserved, GPU Ultra Low Latency, 0.5ms timer, P-core/X3D pinning, session 1:1 raw mouse linearity, FSO compat cleanup, and LowLatency/60Hz replication.",
            cap_note
        );
        SmartFpsPlan {
            tier: base.tier,
            specs: specs.clone(),
            target_fps,
            rendering_api: config.rendering_api.clone(),
            lighting_technology: config.lighting_technology.clone(),
            texture_quality: config.texture_quality.clone(),
            msaa_antialiasing: config.msaa_antialiasing.clone(),
            disable_post_fx: config.disable_post_fx,
            disable_terrain_grass: config.disable_terrain_grass,
            high_priority_process: true,
            high_res_timer_enabled: true,
            boost_profile: base.boost_profile,
            plain_english_summary: summary,
        }
    }

    /// Computes the unified 1-click Maximum FPS + Lowest Latency plan:
    /// Uncapped (`9999`), hardware-recommended rendering API (Vulkan on modern Vulkan-strong GPUs,
    /// Direct3D 11 on GPUs where D3D11 delivers better FPS/stability), Roblox Crash Handler disabled,
    /// and ALL OS/CPU/Timer/Memory/Power/GameMode/GPU/Input/Network optimizations enabled while
    /// keeping 100% native visuals and the 1-10 in-game Graphics slider unlocked.
    pub fn compute_unified_max_fps_vulkan_plan_for_specs(
        specs: &HardwareFpsSpecs,
        config: &AppConfig,
    ) -> SmartFpsPlan {
        let base = Self::compute_plan_for_specs(specs, &config.rendering_api);
        let hz = specs.max_monitor_hz.max(60);
        let (chosen_api, api_reason) = recommend_graphics_api_for_specs(specs);
        let api_note = match chosen_api {
            RenderingApi::Vulkan => format!("Vulkan + DXGI Layered Flip ({})", api_reason),
            _ => format!("Direct3D 11 ({})", api_reason),
        };
        let summary = format!(
            "Unified Max FPS & Min Latency: Uncapped (9999 FPS) on {} for your {} Hz display with 100% native visuals preserved, Roblox Crash Handler disabled, 0.5ms timer, P-core/X3D pinning, working-set protection, Best Performance power + Windows Game Mode, 1:1 raw mouse, FSO compat cleanup, GPU Ultra Low Latency/Max Perf, and Max Responsiveness tuning.",
            api_note, hz
        );
        SmartFpsPlan {
            tier: base.tier,
            specs: specs.clone(),
            target_fps: UNLIMITED_FPS,
            rendering_api: chosen_api,
            lighting_technology: config.lighting_technology.clone(),
            texture_quality: config.texture_quality.clone(),
            msaa_antialiasing: config.msaa_antialiasing.clone(),
            disable_post_fx: config.disable_post_fx,
            disable_terrain_grass: config.disable_terrain_grass,
            high_priority_process: true,
            high_res_timer_enabled: true,
            boost_profile: NetworkBoostProfile::MaxResponsiveness,
            plain_english_summary: summary,
        }
    }

    /// Runs live hardware detection and applies the unified 1-click Uncapped + Vulkan + CrashHandler-Off preset.
    pub fn apply_unified_max_fps_vulkan(
        current_flags_json: &str,
        config: &mut AppConfig,
    ) -> Result<(SmartFpsPlan, String), String> {
        let specs = Self::detect_hardware_specs();
        Self::apply_unified_max_fps_vulkan_with_specs(current_flags_json, config, &specs)
    }

    /// Deterministic unified 1-click Max FPS + Lowest Latency variant using pre-supplied hardware specs.
    pub fn apply_unified_max_fps_vulkan_with_specs(
        current_flags_json: &str,
        config: &mut AppConfig,
        specs: &HardwareFpsSpecs,
    ) -> Result<(SmartFpsPlan, String), String> {
        Self::apply_smart_maximize_fps_with_mode_and_specs(
            current_flags_json,
            config,
            specs,
            SmartFpsMode::UnifiedMaxFpsVulkan,
        )
    }

    /// Runs live hardware detection and applies the deterministic Ultra-Low Input Lag preset.
    pub fn apply_ultra_low_input_lag(
        current_flags_json: &str,
        config: &mut AppConfig,
    ) -> Result<(SmartFpsPlan, String), String> {
        let specs = Self::detect_hardware_specs();
        Self::apply_ultra_low_input_lag_with_specs(current_flags_json, config, &specs)
    }

    /// Deterministic Ultra-Low Input Lag variant using pre-supplied hardware specs.
    pub fn apply_ultra_low_input_lag_with_specs(
        current_flags_json: &str,
        config: &mut AppConfig,
        specs: &HardwareFpsSpecs,
    ) -> Result<(SmartFpsPlan, String), String> {
        Self::apply_smart_maximize_fps_with_mode_and_specs(
            current_flags_json,
            config,
            specs,
            SmartFpsMode::UltraLowInputLag,
        )
    }

    /// Deterministic Zero-Downgrade variant using pre-supplied hardware specs.
    pub fn apply_lossless_maximize_fps_with_specs(
        current_flags_json: &str,
        config: &mut AppConfig,
        specs: &HardwareFpsSpecs,
    ) -> Result<(SmartFpsPlan, String), String> {
        Self::apply_smart_maximize_fps_with_mode_and_specs(
            current_flags_json,
            config,
            specs,
            SmartFpsMode::LosslessZeroDowngrade,
        )
    }

    /// Runs live hardware detection, saves a 1-click undo backup of previous user settings (if not already backed up),
    /// applies the tailored `SmartFpsPlan` to `AppConfig` + FastFlags JSON + `ClientAppSettings.json` + GPU driver sync,
    /// and returns `(SmartFpsPlan, updated_flags_json)`.
    pub fn apply_smart_maximize_fps(
        current_flags_json: &str,
        config: &mut AppConfig,
    ) -> Result<(SmartFpsPlan, String), String> {
        let specs = Self::detect_hardware_specs();
        Self::apply_smart_maximize_fps_with_specs(current_flags_json, config, &specs)
    }

    /// Deterministic variant of `apply_smart_maximize_fps` using pre-supplied hardware specs.
    pub fn apply_smart_maximize_fps_with_specs(
        current_flags_json: &str,
        config: &mut AppConfig,
        specs: &HardwareFpsSpecs,
    ) -> Result<(SmartFpsPlan, String), String> {
        Self::apply_smart_maximize_fps_with_mode_and_specs(
            current_flags_json,
            config,
            specs,
            SmartFpsMode::BalancedHardwareAuto,
        )
    }

    pub fn apply_smart_maximize_fps_with_mode_and_specs(
        current_flags_json: &str,
        config: &mut AppConfig,
        specs: &HardwareFpsSpecs,
        mode: SmartFpsMode,
    ) -> Result<(SmartFpsPlan, String), String> {
        let plan = match mode {
            SmartFpsMode::UnifiedMaxFpsVulkan => {
                Self::compute_unified_max_fps_vulkan_plan_for_specs(specs, config)
            }
            SmartFpsMode::LosslessZeroDowngrade => {
                Self::compute_lossless_plan_for_specs(specs, config)
            }
            SmartFpsMode::UltraLowInputLag => {
                Self::compute_ultra_low_input_lag_plan_for_specs(specs, config)
            }
            SmartFpsMode::BalancedHardwareAuto => {
                Self::compute_plan_for_specs(specs, &config.rendering_api)
            }
        };

        // Stage all mutations on a clone so any JSON/boost error leaves `config` (including
        // `smart_fps_backup`, `target_fps`, `rendering_api`, and `custom_flags`) untouched.
        let mut staged_cfg = config.clone();

        // Preserve original pre-optimization settings so the user can restore in 1 click anytime
        if staged_cfg.smart_fps_backup.is_none() {
            staged_cfg.smart_fps_backup = Some(SmartFpsBackup {
                target_fps: staged_cfg.target_fps,
                rendering_api: staged_cfg.rendering_api.clone(),
                lighting_technology: staged_cfg.lighting_technology.clone(),
                texture_quality: staged_cfg.texture_quality.clone(),
                msaa_antialiasing: staged_cfg.msaa_antialiasing.clone(),
                disable_post_fx: staged_cfg.disable_post_fx,
                disable_terrain_grass: staged_cfg.disable_terrain_grass,
                high_priority_process: staged_cfg.high_priority_process,
                high_res_timer_enabled: staged_cfg.high_res_timer_enabled,
                pin_p_cores_enabled: staged_cfg.pin_p_cores_enabled,
                sub_ms_timer_enabled: staged_cfg.sub_ms_timer_enabled,
                protect_memory_priority: staged_cfg.protect_memory_priority,
                auto_best_performance_power: staged_cfg.auto_best_performance_power,
                gpu_driver_max_perf_enabled: staged_cfg.gpu_driver_max_perf_enabled,
                gpu_low_latency_enabled: staged_cfg.gpu_low_latency_enabled,
                gpu_low_latency_mode: staged_cfg.effective_gpu_low_latency_mode(),
                enforce_dedicated_gpu: staged_cfg.enforce_dedicated_gpu,
                disable_mouse_accel_while_playing: staged_cfg.disable_mouse_accel_while_playing,
                vrr_low_latency_cap_enabled: staged_cfg.vrr_low_latency_cap_enabled,
                clean_conflicting_fullscreen_compat: staged_cfg.clean_conflicting_fullscreen_compat,
                network_prediction_mode: staged_cfg.network_prediction_mode.clone(),
                physics_send_rate: staged_cfg.physics_send_rate.clone(),
                active_network_boost: staged_cfg.active_network_boost.clone(),
                disable_crash_handler: staged_cfg.disable_crash_handler,
                high_throughput_packets: staged_cfg.high_throughput_packets,
                auto_windows_game_mode: staged_cfg.auto_windows_game_mode,
                vulkan_dxgi_layered_present: staged_cfg.vulkan_dxgi_layered_present,
                custom_flags: Some(staged_cfg.custom_flags.clone()),
            });
        }

        let (boosted_json, _) = FastFlagManager::apply_network_boost_profile(
            current_flags_json,
            &mut staged_cfg,
            plan.boost_profile,
        )?;

        // Apply all computed SmartFpsPlan fields AFTER apply_network_boost_profile
        // (since apply_network_boost_profile syncs from current_flags_json) so the new
        // hardware-tuned target_fps and graphics settings always take precedence!
        staged_cfg.target_fps = plan.target_fps;
        staged_cfg.rendering_api = plan.rendering_api.clone();
        staged_cfg.lighting_technology = plan.lighting_technology.clone();
        staged_cfg.texture_quality = plan.texture_quality.clone();
        staged_cfg.msaa_antialiasing = plan.msaa_antialiasing.clone();
        staged_cfg.disable_post_fx = plan.disable_post_fx;
        staged_cfg.disable_terrain_grass = plan.disable_terrain_grass;
        staged_cfg.high_priority_process = plan.high_priority_process;
        staged_cfg.high_res_timer_enabled = plan.high_res_timer_enabled;
        staged_cfg.pin_p_cores_enabled = true;
        staged_cfg.sub_ms_timer_enabled = true;
        staged_cfg.protect_memory_priority = true;
        staged_cfg.auto_best_performance_power = true;
        staged_cfg.gpu_driver_max_perf_enabled = true;
        staged_cfg.set_gpu_low_latency_mode(GpuLowLatencyMode::Ultra);
        staged_cfg.enforce_dedicated_gpu = true;
        if mode == SmartFpsMode::UnifiedMaxFpsVulkan {
            staged_cfg.disable_crash_handler = true;
            staged_cfg.disable_mouse_accel_while_playing = true;
            staged_cfg.vrr_low_latency_cap_enabled = false;
            staged_cfg.clean_conflicting_fullscreen_compat = true;
            staged_cfg.auto_windows_game_mode = true;
            staged_cfg.vulkan_dxgi_layered_present = true;
            staged_cfg.network_prediction_mode = NetworkPredictionMode::LowLatency;
            staged_cfg.physics_send_rate = PhysicsSendRate::Hz60;
            staged_cfg.high_throughput_packets = true;
        } else if mode == SmartFpsMode::UltraLowInputLag {
            staged_cfg.disable_mouse_accel_while_playing = true;
            staged_cfg.vrr_low_latency_cap_enabled = specs.max_monitor_hz >= 100;
            staged_cfg.clean_conflicting_fullscreen_compat = true;
            staged_cfg.network_prediction_mode = NetworkPredictionMode::LowLatency;
            staged_cfg.physics_send_rate = PhysicsSendRate::Hz60;
        }
        staged_cfg.active_network_boost = plan.boost_profile.as_config_key().map(|s| s.to_string());
        staged_cfg.smart_fps_summary = Some(format!(
            "{}  --  {}",
            specs.hardware_summary_line(),
            plan.plain_english_summary
        ));

        // Always scrub mixed-case FPS and FRM quality shadow duplicates from custom_flags
        // (FFlagHandleAltEnterFullscreenManually is canonicalized in generate_flags so user "True" overrides survive).
        staged_cfg.custom_flags.retain(|k, _| {
            !k.eq_ignore_ascii_case("DFIntTaskSchedulerTargetFps")
                && !k.eq_ignore_ascii_case("FFlagTaskSchedulerLimitTargetFpsTo240")
                && !k.eq_ignore_ascii_case("FFlagTaskSchedulerLimitTargetFpsTo2402")
                && !k.eq_ignore_ascii_case("FFlagEnableRefreshRateGuard")
                && !k.eq_ignore_ascii_case("DFIntDebugFRMQualityLevelOverride")
        });

        // When switching RenderingApi (BalancedHardwareAuto or UnifiedMaxFpsVulkan), scrub contradictory
        // rendering prefer/disable flags from custom_flags so CrashDoctor reports zero conflicts.
        if matches!(
            mode,
            SmartFpsMode::BalancedHardwareAuto | SmartFpsMode::UnifiedMaxFpsVulkan
        ) {
            staged_cfg.custom_flags.retain(|k, _| {
                if k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferVulkan")
                    || k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D11")
                    || k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D11FL10")
                    || k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D12")
                    || k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableVulkan")
                {
                    return false;
                }
                if k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11") {
                    return false;
                }
                true
            });
        }

        // Regenerate full Player FastFlags map so FPS, Rendering API, MSAA, Textures, PostFX & Grass all sync cleanly
        let full_map: serde_json::Map<String, serde_json::Value> =
            FastFlagManager::generate_flags(&staged_cfg).into_iter().collect();
        let mut merged: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(&FastFlagManager::strip_json_comments(&boosted_json))
                .unwrap_or_default();

        // Sync preset keys from `staged_cfg` (case-insensitively to scrub shadow duplicates)
        merged.retain(|k, _| {
            !k.eq_ignore_ascii_case("DFIntTaskSchedulerTargetFps")
                && !k.eq_ignore_ascii_case("FFlagTaskSchedulerLimitTargetFpsTo240")
                && !k.eq_ignore_ascii_case("FFlagTaskSchedulerLimitTargetFpsTo2402")
                && !k.eq_ignore_ascii_case("FFlagEnableRefreshRateGuard")
                && !k.eq_ignore_ascii_case("FFlagHandleAltEnterFullscreenManually")
                && !k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferVulkan")
                && !k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D11")
                && !k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D11FL10")
                && !k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D12")
                && !k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableVulkan")
                && !k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")
                && !k.eq_ignore_ascii_case("FFlagDebugForceFutureIsBrightPhase3")
                && !k.eq_ignore_ascii_case("DFFlagDebugRenderForceTechnologyVoxel")
                && !k.eq_ignore_ascii_case("DFFlagTextureQualityOverrideEnabled")
                && !k.eq_ignore_ascii_case("DFIntTextureQualityOverride")
                && !k.eq_ignore_ascii_case("FIntAntialiasingQuality")
                && !k.eq_ignore_ascii_case("FFlagDisablePostFx")
                && !k.eq_ignore_ascii_case("FIntFRMMaxGrassDistance")
                && !k.eq_ignore_ascii_case("FIntFRMMinGrassDistance")
                // Never lock DFIntDebugFRMQualityLevelOverride so the user's 1-10 in-game graphics slider always works!
                && !k.eq_ignore_ascii_case("DFIntDebugFRMQualityLevelOverride")
        });
        for (k, v) in full_map {
            merged.insert(k, v);
        }
        let formatted_json = FastFlagManager::format_flags_map_categorized(&merged);

        *config = staged_cfg;

        if !crate::launcher::gpu_driver::is_test_harness_active() {
            let policy = crate::launcher::gpu_driver::GpuTuningPolicy::from_config(config);
            let _ = crate::launcher::gpu_driver::sync_gpu_presentation_force_with_policy(
                config.target_fps,
                policy,
            );
            let _ = FastFlagManager::apply_engine_xml_boost_profile_xml_only(
                config.target_fps,
                Some(plan.boost_profile),
            );
        }

        Ok((plan, formatted_json))
    }

    /// Restores the user's previous FPS & Graphics configuration saved before clicking Maximize FPS.
    pub fn restore_previous_settings(
        current_flags_json: &str,
        config: &mut AppConfig,
    ) -> Result<String, String> {
        let backup = config
            .smart_fps_backup
            .as_ref()
            .ok_or_else(|| "No previous Smart FPS backup found to restore.".to_string())?
            .clone();

        let target_profile = backup
            .active_network_boost
            .as_deref()
            .and_then(NetworkBoostProfile::from_config_key)
            .unwrap_or(NetworkBoostProfile::VanillaDefault);

        // Stage restoration on a clone so invalid JSON preserves `config.smart_fps_backup` intact for retry.
        let mut staged_cfg = config.clone();
        let (restored_boost_json, _) = FastFlagManager::apply_network_boost_profile(
            current_flags_json,
            &mut staged_cfg,
            target_profile,
        )?;

        // Restore all backed-up user fields AFTER apply_network_boost_profile so
        // sync_config_from_flags_map does not retain the optimized FPS/graphics values.
        staged_cfg.smart_fps_backup = None;
        staged_cfg.target_fps = backup.target_fps;
        staged_cfg.rendering_api = backup.rendering_api;
        staged_cfg.lighting_technology = backup.lighting_technology;
        staged_cfg.texture_quality = backup.texture_quality;
        staged_cfg.msaa_antialiasing = backup.msaa_antialiasing;
        staged_cfg.disable_post_fx = backup.disable_post_fx;
        staged_cfg.disable_terrain_grass = backup.disable_terrain_grass;
        staged_cfg.high_priority_process = backup.high_priority_process;
        staged_cfg.high_res_timer_enabled = backup.high_res_timer_enabled;
        staged_cfg.pin_p_cores_enabled = backup.pin_p_cores_enabled;
        staged_cfg.sub_ms_timer_enabled = backup.sub_ms_timer_enabled;
        staged_cfg.protect_memory_priority = backup.protect_memory_priority;
        staged_cfg.auto_best_performance_power = backup.auto_best_performance_power;
        staged_cfg.gpu_driver_max_perf_enabled = backup.gpu_driver_max_perf_enabled;
        staged_cfg.gpu_low_latency_enabled = backup.gpu_low_latency_enabled;
        staged_cfg.gpu_low_latency_mode = if !backup.gpu_low_latency_enabled {
            GpuLowLatencyMode::Off
        } else {
            backup.gpu_low_latency_mode
        };
        staged_cfg.enforce_dedicated_gpu = backup.enforce_dedicated_gpu;
        staged_cfg.disable_mouse_accel_while_playing = backup.disable_mouse_accel_while_playing;
        staged_cfg.vrr_low_latency_cap_enabled = backup.vrr_low_latency_cap_enabled;
        staged_cfg.clean_conflicting_fullscreen_compat = backup.clean_conflicting_fullscreen_compat;
        staged_cfg.network_prediction_mode = backup.network_prediction_mode;
        staged_cfg.physics_send_rate = backup.physics_send_rate;
        staged_cfg.active_network_boost = backup.active_network_boost.clone();
        staged_cfg.disable_crash_handler = backup.disable_crash_handler;
        staged_cfg.high_throughput_packets = backup.high_throughput_packets;
        staged_cfg.auto_windows_game_mode = backup.auto_windows_game_mode;
        staged_cfg.vulkan_dxgi_layered_present = backup.vulkan_dxgi_layered_present;
        staged_cfg.smart_fps_summary = None;

        if let Some(cf) = backup.custom_flags.clone() {
            staged_cfg.custom_flags = cf;
        } else {
            staged_cfg.custom_flags.retain(|k, _| {
                if k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferVulkan")
                    || k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D11")
                    || k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D11FL10")
                    || k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D12")
                    || k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableVulkan")
                {
                    return false;
                }
                if !matches!(staged_cfg.rendering_api, RenderingApi::Vulkan)
                    && k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")
                {
                    return false;
                }
                true
            });
        }

        let mut merged: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(&FastFlagManager::strip_json_comments(&restored_boost_json))
                .unwrap_or_default();
        let preserve_alt_enter_true = merged.iter().any(|(k, v)| {
            k.eq_ignore_ascii_case("FFlagHandleAltEnterFullscreenManually")
                && (v.as_bool() == Some(true)
                    || v.as_str()
                        .map_or(false, |s| s.eq_ignore_ascii_case("true")))
        });
        merged.retain(|k, _| {
            !k.eq_ignore_ascii_case("DFIntTaskSchedulerTargetFps")
                && !k.eq_ignore_ascii_case("FFlagTaskSchedulerLimitTargetFpsTo240")
                && !k.eq_ignore_ascii_case("FFlagTaskSchedulerLimitTargetFpsTo2402")
                && !k.eq_ignore_ascii_case("FFlagEnableRefreshRateGuard")
                && !k.eq_ignore_ascii_case("FFlagHandleAltEnterFullscreenManually")
                && !k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferVulkan")
                && !k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D11")
                && !k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D11FL10")
                && !k.eq_ignore_ascii_case("FFlagDebugGraphicsPreferD3D12")
                && !k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableVulkan")
                && !k.eq_ignore_ascii_case("FFlagDebugGraphicsDisableDirect3D11")
                && !k.eq_ignore_ascii_case("FFlagDebugForceFutureIsBrightPhase3")
                && !k.eq_ignore_ascii_case("DFFlagDebugRenderForceTechnologyVoxel")
                && !k.eq_ignore_ascii_case("DFFlagTextureQualityOverrideEnabled")
                && !k.eq_ignore_ascii_case("DFIntTextureQualityOverride")
                && !k.eq_ignore_ascii_case("FIntAntialiasingQuality")
                && !k.eq_ignore_ascii_case("FFlagDisablePostFx")
                && !k.eq_ignore_ascii_case("FIntFRMMaxGrassDistance")
                && !k.eq_ignore_ascii_case("FIntFRMMinGrassDistance")
                && !k.eq_ignore_ascii_case("DFIntDebugFRMQualityLevelOverride")
                && !k.eq_ignore_ascii_case("DFIntS2PhysicsSenderRate")
                && !k.eq_ignore_ascii_case("DFIntMaxAcceptableUpdateDelay")
                && !k.eq_ignore_ascii_case("DFIntClientPacketMaxDelayMs")
        });

        for (k, v) in FastFlagManager::generate_flags(&staged_cfg) {
            merged.insert(k, v);
        }
        if preserve_alt_enter_true {
            merged.insert(
                "FFlagHandleAltEnterFullscreenManually".to_string(),
                serde_json::json!("True"),
            );
        }
        let formatted_json = FastFlagManager::format_flags_map_categorized(&merged);

        *config = staged_cfg;

        if !crate::launcher::gpu_driver::is_test_harness_active() {
            let policy = crate::launcher::gpu_driver::GpuTuningPolicy::from_config(config);
            let _ = crate::launcher::gpu_driver::sync_gpu_presentation_force_with_policy(
                config.target_fps,
                policy,
            );
            let active_opt = config
                .active_network_boost
                .as_deref()
                .and_then(NetworkBoostProfile::from_config_key);
            let _ = FastFlagManager::apply_engine_xml_boost_profile_xml_only(
                config.target_fps,
                active_opt,
            );
            let _ = crate::launcher::process::configure_crash_handler_for_installed(
                config.disable_crash_handler,
            );
        }

        Ok(formatted_json)
    }
}

fn detect_logical_cores() -> u32 {
    (crate::launcher::perf_runtime::logical_processor_count().min(u32::MAX as usize) as u32).max(1)
}

fn query_system_memory_mb() -> (u64, u64) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::{
            GlobalMemoryStatusEx, MEMORYSTATUSEX,
        };
        unsafe {
            let mut mem: MEMORYSTATUSEX = std::mem::zeroed();
            mem.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
            if GlobalMemoryStatusEx(&mut mem) != 0 && mem.ullTotalPhys > 0 {
                let total_mb = mem.ullTotalPhys / (1024 * 1024);
                let avail_mb = mem.ullAvailPhys / (1024 * 1024);
                return (total_mb.max(1024), avail_mb);
            }
        }
    }
    (8192, 4096)
}

fn query_cpu_brand_string() -> String {
    #[cfg(windows)]
    {
        if let Some(brand) = query_hklm_string(
            r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
            "ProcessorNameString",
        ) {
            let clean = sanitize_ascii(&brand);
            if !clean.is_empty() {
                return clean;
            }
        }
    }
    "x86/x64 Processor".to_string()
}

pub fn classify_gpu_adapter(name: &str, vram_mb: u32) -> (bool, String) {
    let lower = name.to_ascii_lowercase();
    let vendor = if lower.contains("nvidia")
        || lower.contains("geforce")
        || lower.contains("quadro")
        || lower.contains("rtx")
        || lower.contains("gtx")
    {
        "NVIDIA"
    } else if lower.contains("amd") || lower.contains("radeon") {
        "AMD"
    } else if lower.contains("intel") || lower.contains("arc") || lower.contains("iris") {
        "Intel"
    } else {
        "Generic"
    };

    let explicit_igpu = lower.contains("uhd graphics")
        || lower.contains("hd graphics")
        || lower.contains("iris")
        || lower.contains("intel(r) graphics")
        || lower.contains("radeon(tm) graphics")
        || (lower.contains("radeon graphics") && !lower.contains("rx "))
        || lower.contains("vega 3")
        || lower.contains("vega 6")
        || lower.contains("vega 7")
        || lower.contains("vega 8")
        || lower.contains("vega 11")
        || lower.contains("780m")
        || lower.contains("760m")
        || lower.contains("740m")
        || lower.contains("680m")
        || lower.contains("660m")
        || lower.contains("610m")
        || lower.contains("880m")
        || lower.contains("890m")
        || lower.contains("microsoft basic");

    let explicit_dgpu = lower.contains("geforce")
        || lower.contains("rtx ")
        || lower.contains("gtx ")
        || lower.contains("quadro")
        || lower.contains("radeon rx")
        || lower.contains("radeon pro")
        || lower.contains("intel(r) arc")
        || lower.contains("arc a")
        || lower.contains("arc b");

    let is_dedicated = if explicit_dgpu {
        true
    } else if explicit_igpu {
        false
    } else {
        vram_mb >= 2048
    };

    (is_dedicated, vendor.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DxgiGpuProbe {
    name: String,
    vendor_id: u32,
    device_id: u32,
    vram_mb: u32,
    #[allow(dead_code)]
    shared_mb: u32,
    is_dedicated: bool,
    vendor: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct VulkanHardwareProbe {
    vulkan_verified_hw: bool,
    vulkan_api_major: u32,
    vulkan_api_minor: u32,
    #[allow(dead_code)]
    vulkan_device_name: String,
    #[allow(dead_code)]
    vulkan_is_discrete: bool,
    #[allow(dead_code)]
    icd_registry_present: bool,
}

fn infer_pci_vendor_id(vendor: &str, name: &str) -> u32 {
    let lower = name.to_ascii_lowercase();
    if vendor.eq_ignore_ascii_case("NVIDIA")
        || lower.contains("nvidia")
        || lower.contains("geforce")
        || lower.contains("rtx")
        || lower.contains("gtx")
    {
        0x10DE
    } else if vendor.eq_ignore_ascii_case("AMD")
        || lower.contains("amd")
        || lower.contains("radeon")
    {
        0x1002
    } else if vendor.eq_ignore_ascii_case("Intel")
        || lower.contains("intel")
        || lower.contains("iris")
        || is_intel_arc_gpu(&lower)
    {
        0x8086
    } else if is_software_only_gpu_name(name) {
        0x1414
    } else {
        0
    }
}

#[cfg(windows)]
fn vendor_name_from_pci_id(vendor_id: u32, name: &str) -> String {
    match vendor_id {
        0x10DE => "NVIDIA".to_string(),
        0x1002 | 0x1022 => "AMD".to_string(),
        0x8086 => "Intel".to_string(),
        0x1414 => "Microsoft".to_string(),
        _ => classify_gpu_adapter(name, 0).1,
    }
}

#[inline]
#[cfg_attr(not(windows), allow(dead_code))]
fn decode_vulkan_api_version(raw: u32) -> (u32, u32) {
    ((raw >> 22) & 0x7F, (raw >> 12) & 0x3FF)
}

#[cfg(all(windows, target_pointer_width = "32"))]
fn query_registry_vram_mb_for_adapter_name(adapter_name: &str) -> Option<u32> {
    let class_base =
        r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let target_lower = adapter_name.trim().to_ascii_lowercase();
    let mut exact_vram: Option<u32> = None;
    let mut fuzzy_vram: Option<u32> = None;

    for idx in 0..16 {
        let subkey = format!("{}\\{:04}", class_base, idx);
        let Some(raw_desc) = query_hklm_string(&subkey, "DriverDesc")
            .or_else(|| query_hklm_string(&subkey, "HardwareInformation.AdapterString"))
        else {
            continue;
        };
        let clean = sanitize_ascii(&raw_desc).to_ascii_lowercase();
        if clean.is_empty() {
            continue;
        }
        let Some(vram_bytes) =
            query_hklm_u64_or_binary(&subkey, "HardwareInformation.qwMemorySize")
        else {
            continue;
        };
        let mb = (vram_bytes / (1024 * 1024)).min(u32::MAX as u64) as u32;
        if mb == 0 {
            continue;
        }
        if clean == target_lower {
            exact_vram = Some(exact_vram.map_or(mb, |prev| prev.max(mb)));
        } else if !target_lower.is_empty()
            && (clean.contains(&target_lower) || target_lower.contains(&clean))
        {
            fuzzy_vram = Some(fuzzy_vram.map_or(mb, |prev| prev.max(mb)));
        }
    }

    exact_vram.or(fuzzy_vram)
}

#[cfg(windows)]
fn probe_dxgi_best_gpu() -> Option<DxgiGpuProbe> {
    if crate::launcher::gpu_driver::is_test_harness_active() {
        return None;
    }

    use core::ffi::c_void;
    use windows_sys::core::GUID;
    use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;

    const IID_IDXGIFACTORY1: GUID = GUID {
        data1: 0x770a_ae78,
        data2: 0xf26f,
        data3: 0x4dba,
        data4: [0xa8, 0x29, 0x25, 0x3c, 0x83, 0xd1, 0xb3, 0x87],
    };
    const IID_IDXGIFACTORY6: GUID = GUID {
        data1: 0xc1b6_694f,
        data2: 0xff09,
        data3: 0x44a9,
        data4: [0xb0, 0x3c, 0x77, 0x90, 0x0a, 0x0a, 0x1d, 0x17],
    };
    const IID_IDXGIADAPTER1: GUID = GUID {
        data1: 0x2903_8f61,
        data2: 0x3839,
        data3: 0x4626,
        data4: [0x91, 0xfd, 0x08, 0x68, 0x79, 0x01, 0x1a, 0x05],
    };
    const DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE: u32 = 2;
    const DXGI_ADAPTER_FLAG_SOFTWARE: u32 = 2;

    #[repr(C)]
    struct Luid {
        low_part: u32,
        high_part: i32,
    }

    #[repr(C)]
    struct DxgiAdapterDesc1 {
        description: [u16; 128],
        vendor_id: u32,
        device_id: u32,
        sub_sys_id: u32,
        revision: u32,
        dedicated_video_memory: usize,
        dedicated_system_memory: usize,
        shared_system_memory: usize,
        adapter_luid: Luid,
        flags: u32,
    }

    struct DllGuard(HMODULE);
    impl Drop for DllGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = FreeLibrary(self.0);
                }
            }
        }
    }

    struct ComPtr(*mut c_void);
    impl Drop for ComPtr {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let vtbl = *(self.0 as *const *const *const c_void);
                    if !vtbl.is_null() {
                        let release_fn: unsafe extern "system" fn(*mut c_void) -> u32 =
                            std::mem::transmute(*vtbl.add(2));
                        let _ = release_fn(self.0);
                    }
                }
            }
        }
    }

    type CreateDxgiFactory1Fn =
        unsafe extern "system" fn(riid: *const GUID, pp_factory: *mut *mut c_void) -> i32;
    type QueryInterfaceFn = unsafe extern "system" fn(
        this: *mut c_void,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> i32;
    type EnumAdapters1Fn = unsafe extern "system" fn(
        this: *mut c_void,
        adapter: u32,
        pp_adapter: *mut *mut c_void,
    ) -> i32;
    type EnumAdapterByGpuPrefFn = unsafe extern "system" fn(
        this: *mut c_void,
        adapter: u32,
        gpu_preference: u32,
        riid: *const GUID,
        ppv_adapter: *mut *mut c_void,
    ) -> i32;
    type GetDesc1Fn =
        unsafe extern "system" fn(this: *mut c_void, p_desc: *mut DxgiAdapterDesc1) -> i32;

    unsafe {
        let hmod = crate::launcher::gpu_driver::load_system_dll("dxgi.dll");
        if hmod.is_null() {
            return None;
        }
        // Keep `_dll` declared first so all COM guards drop before `FreeLibrary`.
        let _dll = DllGuard(hmod);

        let create_proc = GetProcAddress(hmod, b"CreateDXGIFactory1\0".as_ptr())?;
        let create_factory1: CreateDxgiFactory1Fn = std::mem::transmute(create_proc);

        let mut factory1_raw: *mut c_void = std::ptr::null_mut();
        if create_factory1(&IID_IDXGIFACTORY1, &mut factory1_raw) < 0 || factory1_raw.is_null() {
            return None;
        }
        let factory1 = ComPtr(factory1_raw);
        let f1_vtbl = *(factory1.0 as *const *const *const c_void);
        if f1_vtbl.is_null() {
            return None;
        }

        let mut best_hw: Option<(u64, DxgiGpuProbe)> = None;
        let mut best_sw: Option<DxgiGpuProbe> = None;

        let mut evaluate_adapter = |adapter_raw: *mut c_void, high_perf_first: bool| {
            let adapter = ComPtr(adapter_raw);
            let desc: DxgiAdapterDesc1 = {
                let a_vtbl = *(adapter.0 as *const *const *const c_void);
                if a_vtbl.is_null() {
                    return;
                }
                let get_desc1: GetDesc1Fn = std::mem::transmute(*a_vtbl.add(10));
                let mut d: DxgiAdapterDesc1 = std::mem::zeroed();
                if get_desc1(adapter.0, &mut d) < 0 {
                    return;
                }
                d
            };
            let nul_pos = desc
                .description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(desc.description.len());
            let name = sanitize_ascii(&String::from_utf16_lossy(&desc.description[..nul_pos]));
            if name.is_empty() {
                return;
            }

            let is_software = (desc.flags & DXGI_ADAPTER_FLAG_SOFTWARE) != 0
                || desc.vendor_id == 0x1414
                || is_software_only_gpu_name(&name);
            let dxgi_vram_mb = ((desc.dedicated_video_memory as u64) / (1024 * 1024)) as u32;
            #[cfg(target_pointer_width = "32")]
            let vram_mb = query_registry_vram_mb_for_adapter_name(&name)
                .map_or(dxgi_vram_mb, |reg_mb| dxgi_vram_mb.max(reg_mb));
            #[cfg(not(target_pointer_width = "32"))]
            let vram_mb = dxgi_vram_mb;
            let shared_mb = ((desc.shared_system_memory as u64) / (1024 * 1024)) as u32;
            let vendor = vendor_name_from_pci_id(desc.vendor_id, &name);
            let is_dedicated = if is_software {
                false
            } else {
                classify_gpu_adapter(&name, vram_mb).0 || (desc.vendor_id == 0x10DE && vram_mb >= 512)
            };

            let probe = DxgiGpuProbe {
                name,
                vendor_id: desc.vendor_id,
                device_id: desc.device_id,
                vram_mb,
                shared_mb,
                is_dedicated,
                vendor,
            };

            if is_software {
                if best_sw.is_none() {
                    best_sw = Some(probe);
                }
            } else {
                let tier_bonus = if is_dedicated { 10_000_000u64 } else { 100_000u64 };
                let pref_bonus = if high_perf_first { 1u64 } else { 0u64 };
                let score = tier_bonus + (vram_mb as u64) * 16 + pref_bonus;
                if best_hw.as_ref().map_or(true, |(b_score, _)| score > *b_score) {
                    best_hw = Some((score, probe));
                }
            }
        };

        // Prefer IDXGIFactory6::EnumAdapterByGpuPreference(HIGH_PERFORMANCE = 2) when available
        let mut enumerated_any = false;
        let qi: QueryInterfaceFn = std::mem::transmute(*f1_vtbl.add(0));
        let mut factory6_raw: *mut c_void = std::ptr::null_mut();
        if qi(factory1.0, &IID_IDXGIFACTORY6, &mut factory6_raw) >= 0 && !factory6_raw.is_null() {
            let factory6 = ComPtr(factory6_raw);
            let f6_vtbl = *(factory6.0 as *const *const *const c_void);
            if !f6_vtbl.is_null() {
                let enum_by_pref: EnumAdapterByGpuPrefFn = std::mem::transmute(*f6_vtbl.add(29));
                for idx in 0..32u32 {
                    let mut adapter_raw: *mut c_void = std::ptr::null_mut();
                    let hr = enum_by_pref(
                        factory6.0,
                        idx,
                        DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
                        &IID_IDXGIADAPTER1,
                        &mut adapter_raw,
                    );
                    if hr < 0 || adapter_raw.is_null() {
                        break;
                    }
                    enumerated_any = true;
                    evaluate_adapter(adapter_raw, idx == 0);
                }
            }
        }

        // Clean fallback to IDXGIFactory1::EnumAdapters1
        if !enumerated_any {
            let enum_adapters1: EnumAdapters1Fn = std::mem::transmute(*f1_vtbl.add(12));
            for idx in 0..32u32 {
                let mut adapter_raw: *mut c_void = std::ptr::null_mut();
                let hr = enum_adapters1(factory1.0, idx, &mut adapter_raw);
                if hr < 0 || adapter_raw.is_null() {
                    break;
                }
                evaluate_adapter(adapter_raw, false);
            }
        }

        best_hw.map(|(_, probe)| probe).or(best_sw)
    }
}

#[cfg(not(windows))]
fn probe_dxgi_best_gpu() -> Option<DxgiGpuProbe> {
    None
}

#[cfg(windows)]
fn has_enabled_vulkan_icd_in_registry() -> bool {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::ERROR_NO_MORE_ITEMS;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegEnumValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_DWORD,
    };

    let check_key = |subkey: &str| -> bool {
        let sub_w: Vec<u16> = OsStr::new(subkey)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            let mut hkey: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(HKEY_LOCAL_MACHINE, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
                return false;
            }
            let mut found = false;
            let mut index = 0u32;
            let mut name_buf = [0u16; 512];
            let mut data_buf = [0u8; 16];
            loop {
                let mut name_len = name_buf.len() as u32;
                let mut data_len = data_buf.len() as u32;
                let mut val_type = 0u32;
                let status = RegEnumValueW(
                    hkey,
                    index,
                    name_buf.as_mut_ptr(),
                    &mut name_len,
                    std::ptr::null(),
                    &mut val_type,
                    data_buf.as_mut_ptr(),
                    &mut data_len,
                );
                if status == ERROR_NO_MORE_ITEMS {
                    break;
                }
                index = index.saturating_add(1);
                if status == 0 && val_type == REG_DWORD && data_len >= 4 {
                    let disabled = u32::from_le_bytes([
                        data_buf[0],
                        data_buf[1],
                        data_buf[2],
                        data_buf[3],
                    ]);
                    if disabled == 0 && name_len > 0 {
                        let val_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
                        if val_name.to_ascii_lowercase().ends_with(".json") {
                            found = true;
                            break;
                        }
                    }
                }
                if index >= 128 {
                    break;
                }
            }
            RegCloseKey(hkey);
            found
        }
    };

    if check_key(r"SOFTWARE\Khronos\Vulkan\Drivers") {
        return true;
    }
    #[cfg(target_pointer_width = "32")]
    {
        if check_key(r"SOFTWARE\WOW6432Node\Khronos\Vulkan\Drivers") {
            return true;
        }
    }
    false
}

#[cfg(windows)]
fn probe_vulkan_hardware_device(
    preferred_vendor_id: u32,
    preferred_device_id: u32,
) -> VulkanHardwareProbe {
    if crate::launcher::gpu_driver::is_test_harness_active() {
        return VulkanHardwareProbe::default();
    }

    use core::ffi::c_void;
    use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;

    const VK_STRUCTURE_TYPE_APPLICATION_INFO: u32 = 0;
    const VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO: u32 = 1;
    const VK_PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU: u32 = 1;
    const VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU: u32 = 2;
    const VK_PHYSICAL_DEVICE_TYPE_CPU: u32 = 4;

    #[repr(C)]
    struct VkApplicationInfo {
        s_type: u32,
        p_next: *const c_void,
        p_application_name: *const u8,
        application_version: u32,
        p_engine_name: *const u8,
        engine_version: u32,
        api_version: u32,
    }

    #[repr(C)]
    struct VkInstanceCreateInfo {
        s_type: u32,
        p_next: *const c_void,
        flags: u32,
        p_application_info: *const VkApplicationInfo,
        enabled_layer_count: u32,
        pp_enabled_layer_names: *const *const u8,
        enabled_extension_count: u32,
        pp_enabled_extension_names: *const *const u8,
    }

    #[repr(C, align(8))]
    struct VkPhysicalDevicePropertiesRaw {
        api_version: u32,
        driver_version: u32,
        vendor_id: u32,
        device_id: u32,
        device_type: u32,
        device_name: [u8; 256],
        pipeline_cache_uuid: [u8; 16],
        // Covers VkPhysicalDeviceLimits + VkPhysicalDeviceSparseProperties safely with headroom
        _tail: [u8; 1024],
    }

    type VkEnumerateInstanceVersionFn = unsafe extern "system" fn(p_api_version: *mut u32) -> i32;
    type VkCreateInstanceFn = unsafe extern "system" fn(
        p_create_info: *const VkInstanceCreateInfo,
        p_allocator: *const c_void,
        p_instance: *mut *mut c_void,
    ) -> i32;
    type VkDestroyInstanceFn =
        unsafe extern "system" fn(instance: *mut c_void, p_allocator: *const c_void);
    type VkEnumeratePhysicalDevicesFn = unsafe extern "system" fn(
        instance: *mut c_void,
        p_physical_device_count: *mut u32,
        p_physical_devices: *mut *mut c_void,
    ) -> i32;
    type VkGetPhysicalDevicePropertiesFn = unsafe extern "system" fn(
        physical_device: *mut c_void,
        p_properties: *mut VkPhysicalDevicePropertiesRaw,
    );

    struct DllGuard(HMODULE);
    impl Drop for DllGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = FreeLibrary(self.0);
                }
            }
        }
    }

    struct VkInstanceGuard {
        instance: *mut c_void,
        destroy_fn: VkDestroyInstanceFn,
    }
    impl Drop for VkInstanceGuard {
        fn drop(&mut self) {
            if !self.instance.is_null() {
                unsafe {
                    (self.destroy_fn)(self.instance, std::ptr::null());
                }
            }
        }
    }

    let icd_registry_present = has_enabled_vulkan_icd_in_registry();

    unsafe {
        let hmod = crate::launcher::gpu_driver::load_system_dll("vulkan-1.dll");
        if hmod.is_null() {
            return VulkanHardwareProbe {
                icd_registry_present,
                ..Default::default()
            };
        }
        // Keep `_dll` declared before `_instance_guard` so vkDestroyInstance runs before FreeLibrary.
        let _dll = DllGuard(hmod);

        let (Some(p_create), Some(p_destroy), Some(p_enum_devs), Some(p_get_props)) = (
            GetProcAddress(hmod, b"vkCreateInstance\0".as_ptr()),
            GetProcAddress(hmod, b"vkDestroyInstance\0".as_ptr()),
            GetProcAddress(hmod, b"vkEnumeratePhysicalDevices\0".as_ptr()),
            GetProcAddress(hmod, b"vkGetPhysicalDeviceProperties\0".as_ptr()),
        ) else {
            return VulkanHardwareProbe {
                icd_registry_present,
                ..Default::default()
            };
        };

        let vk_create_instance: VkCreateInstanceFn = std::mem::transmute(p_create);
        let vk_destroy_instance: VkDestroyInstanceFn = std::mem::transmute(p_destroy);
        let vk_enum_devs: VkEnumeratePhysicalDevicesFn = std::mem::transmute(p_enum_devs);
        let vk_get_props: VkGetPhysicalDevicePropertiesFn = std::mem::transmute(p_get_props);

        let loader_ver = if let Some(p_enum_ver) =
            GetProcAddress(hmod, b"vkEnumerateInstanceVersion\0".as_ptr())
        {
            let enum_ver: VkEnumerateInstanceVersionFn = std::mem::transmute(p_enum_ver);
            let mut raw_ver: u32 = 1 << 22;
            if enum_ver(&mut raw_ver) == 0 {
                decode_vulkan_api_version(raw_ver)
            } else {
                (1, 0)
            }
        } else {
            (1, 0)
        };

        let app_info = VkApplicationInfo {
            s_type: VK_STRUCTURE_TYPE_APPLICATION_INFO,
            p_next: std::ptr::null(),
            p_application_name: b"OxideStrap\0".as_ptr(),
            application_version: 1,
            p_engine_name: b"OxideStrap\0".as_ptr(),
            engine_version: 1,
            api_version: 1 << 22, // Vulkan 1.0 instance succeeds on every Vulkan 1.0-1.4 ICD
        };
        let create_info = VkInstanceCreateInfo {
            s_type: VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO,
            p_next: std::ptr::null(),
            flags: 0,
            p_application_info: &app_info,
            enabled_layer_count: 0,
            pp_enabled_layer_names: std::ptr::null(),
            enabled_extension_count: 0,
            pp_enabled_extension_names: std::ptr::null(),
        };

        let mut instance: *mut c_void = std::ptr::null_mut();
        if vk_create_instance(&create_info, std::ptr::null(), &mut instance) != 0
            || instance.is_null()
        {
            return VulkanHardwareProbe {
                icd_registry_present,
                ..Default::default()
            };
        }
        let _instance_guard = VkInstanceGuard {
            instance,
            destroy_fn: vk_destroy_instance,
        };

        let mut dev_count: u32 = 0;
        if vk_enum_devs(instance, &mut dev_count, std::ptr::null_mut()) < 0 || dev_count == 0 {
            return VulkanHardwareProbe {
                icd_registry_present,
                ..Default::default()
            };
        }
        let capped = (dev_count as usize).min(16);
        let mut devs = vec![std::ptr::null_mut(); capped];
        let mut fetched = capped as u32;
        if vk_enum_devs(instance, &mut fetched, devs.as_mut_ptr()) < 0 || fetched == 0 {
            return VulkanHardwareProbe {
                icd_registry_present,
                ..Default::default()
            };
        }

        let mut best: Option<(u64, VulkanHardwareProbe)> = None;
        for &phys_dev in &devs[..(fetched as usize).min(devs.len())] {
            if phys_dev.is_null() {
                continue;
            }
            let mut props: VkPhysicalDevicePropertiesRaw = std::mem::zeroed();
            vk_get_props(phys_dev, &mut props);

            // Accept ONLY Discrete (2) or Integrated (1) hardware GPUs; reject CPU (4) / virtual / software
            if props.device_type == VK_PHYSICAL_DEVICE_TYPE_CPU
                || (props.device_type != VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU
                    && props.device_type != VK_PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU)
            {
                continue;
            }
            if props.vendor_id == 0x1414 {
                continue;
            }

            let nul = props
                .device_name
                .iter()
                .position(|&b| b == 0)
                .unwrap_or(props.device_name.len());
            let dev_name = sanitize_ascii(&String::from_utf8_lossy(&props.device_name[..nul]));
            let lower_name = dev_name.to_ascii_lowercase();
            if is_software_only_gpu_name(&dev_name)
                || lower_name.contains("lavapipe")
                || lower_name.contains("llvmpipe")
                || lower_name.contains("swiftshader")
                || lower_name.contains("software")
            {
                continue;
            }

            let dev_ver = decode_vulkan_api_version(props.api_version);
            let (eff_major, eff_minor) = if dev_ver <= loader_ver {
                dev_ver
            } else {
                loader_ver
            };
            let is_discrete = props.device_type == VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU;

            let dxgi_match_bonus = if preferred_vendor_id != 0
                && props.vendor_id == preferred_vendor_id
                && (preferred_device_id == 0 || props.device_id == preferred_device_id)
            {
                1_000_000_000u64
            } else {
                0u64
            };
            let discrete_bonus = if is_discrete { 10_000_000u64 } else { 1_000_000u64 };
            let ver_score = (eff_major as u64) * 10_000 + (eff_minor as u64) * 100;
            let score = dxgi_match_bonus + discrete_bonus + ver_score;

            let candidate = VulkanHardwareProbe {
                vulkan_verified_hw: true,
                vulkan_api_major: eff_major,
                vulkan_api_minor: eff_minor,
                vulkan_device_name: dev_name,
                vulkan_is_discrete: is_discrete,
                icd_registry_present,
            };
            if best.as_ref().map_or(true, |(b_score, _)| score > *b_score) {
                best = Some((score, candidate));
            }
        }

        best.map(|(_, p)| p).unwrap_or(VulkanHardwareProbe {
            icd_registry_present,
            ..Default::default()
        })
    }
}

#[cfg(not(windows))]
fn probe_vulkan_hardware_device(
    _preferred_vendor_id: u32,
    _preferred_device_id: u32,
) -> VulkanHardwareProbe {
    VulkanHardwareProbe::default()
}

fn query_best_gpu_adapter() -> (String, u32, bool, String) {
    #[cfg(windows)]
    {
        let class_base =
            r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
        let mut best: Option<(u64, String, u32, bool, String)> = None;

        for idx in 0..16 {
            let subkey = format!("{}\\{:04}", class_base, idx);
            let desc_opt = query_hklm_string(&subkey, "DriverDesc")
                .or_else(|| query_hklm_string(&subkey, "HardwareInformation.AdapterString"));
            let Some(raw_desc) = desc_opt else {
                continue;
            };
            let clean_desc = sanitize_ascii(&raw_desc);
            if clean_desc.is_empty() {
                continue;
            }
            let lower = clean_desc.to_ascii_lowercase();
            let is_software_fallback = lower.contains("microsoft basic render")
                || lower.contains("remote display")
                || lower.contains("hyper-v video");

            let vram_bytes = query_hklm_u64_or_binary(&subkey, "HardwareInformation.qwMemorySize")
                .or_else(|| query_hklm_u64_or_binary(&subkey, "HardwareInformation.MemorySize"))
                .unwrap_or(0);
            let vram_mb = (vram_bytes / (1024 * 1024)) as u32;
            let (is_dedicated, vendor) = classify_gpu_adapter(&clean_desc, vram_mb);

            let score = if is_software_fallback {
                1
            } else {
                (if is_dedicated { 1_000_000_u64 } else { 10_000_u64 }) + (vram_mb as u64)
            };

            if best.as_ref().map_or(true, |(b_score, _, _, _, _)| score > *b_score) {
                best = Some((score, clean_desc, vram_mb, is_dedicated, vendor));
            }
        }

        if let Some((_, name, vram_mb, is_dedicated, vendor)) = best {
            return (name, vram_mb, is_dedicated, vendor);
        }
    }

    (
        "Standard Windows Graphics Adapter".to_string(),
        0,
        false,
        "Generic".to_string(),
    )
}

#[cfg(windows)]
fn query_hklm_string(subkey: &str, value_name: &str) -> Option<String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
        REG_EXPAND_SZ, REG_SZ,
    };

    let sub_w: Vec<u16> = OsStr::new(subkey).encode_wide().chain(std::iter::once(0)).collect();
    let val_w: Vec<u16> = OsStr::new(value_name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let mut buf = [0u16; 512];
        let mut size = (buf.len() * 2) as u32;
        let mut val_type = 0u32;
        let status = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            std::ptr::null_mut(),
            &mut val_type,
            buf.as_mut_ptr() as *mut u8,
            &mut size,
        );
        RegCloseKey(hkey);
        if status == 0 && (val_type == REG_SZ || val_type == REG_EXPAND_SZ) {
            let raw_len = (size as usize / 2).min(buf.len());
            let nul_len = buf[..raw_len]
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(raw_len);
            let s = String::from_utf16_lossy(&buf[..nul_len]);
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

#[cfg(windows)]
fn query_hklm_u64_or_binary(subkey: &str, value_name: &str) -> Option<u64> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
        REG_BINARY, REG_DWORD, REG_QWORD,
    };

    let sub_w: Vec<u16> = OsStr::new(subkey).encode_wide().chain(std::iter::once(0)).collect();
    let val_w: Vec<u16> = OsStr::new(value_name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let mut buf = [0u8; 16];
        let mut size = buf.len() as u32;
        let mut val_type = 0u32;
        let status = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            std::ptr::null_mut(),
            &mut val_type,
            buf.as_mut_ptr(),
            &mut size,
        );
        RegCloseKey(hkey);
        if status != 0 {
            return None;
        }
        if (val_type == REG_QWORD || val_type == REG_BINARY) && size >= 8 {
            let mut arr = [0u8; 8];
            arr.copy_from_slice(&buf[..8]);
            return Some(u64::from_le_bytes(arr));
        }
        if (val_type == REG_DWORD || val_type == REG_BINARY) && size >= 4 {
            let mut arr = [0u8; 4];
            arr.copy_from_slice(&buf[..4]);
            return Some(u32::from_le_bytes(arr) as u64);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_live_hardware_detection_returns_valid_specs() {
        let specs = SmartFpsOptimizer::detect_hardware_specs();
        assert!(specs.cpu_threads >= 1);
        assert!(specs.total_ram_mb >= 1024);
        assert!(specs.max_monitor_hz >= 60);
        assert!(!specs.cpu_brand.is_empty());
        assert!(!specs.gpu_name.is_empty());
        assert!(specs.hardware_summary_line().is_ascii());
    }

    #[test]
    fn test_smart_plan_entry_integrated_laptop_avoids_thermal_throttle() {
        let laptop = HardwareFpsSpecs {
            cpu_brand: "Intel(R) Core(TM) i3-1005G1 CPU @ 1.20GHz".to_string(),
            cpu_threads: 4,
            has_avx2: true,
            total_ram_mb: 8192,
            avail_ram_mb: 3500,
            gpu_name: "Intel(R) UHD Graphics".to_string(),
            gpu_vram_mb: 128,
            gpu_is_dedicated: false,
            gpu_vendor: "Intel".to_string(),
            max_monitor_hz: 60,
            gpu_vendor_id: 0x8086,
            ..Default::default()
        };
        let plan = SmartFpsOptimizer::compute_plan_for_specs(&laptop, &RenderingApi::Vulkan);
        assert_eq!(plan.tier, HardwarePerfTier::EntryOrIntegrated);
        // Smartly unlocks to 120 FPS (2x 60Hz) instead of pegging weak dual-core at 9999 FPS
        assert_eq!(plan.target_fps, 120);
        // Switches unstable Vulkan on legacy Intel iGPU to stable Direct3D 11
        assert_eq!(plan.rendering_api, RenderingApi::Direct3D11);
        assert_eq!(plan.msaa_antialiasing, MsaaLevel::Off);
        assert!(plan.disable_post_fx);
        assert!(plan.disable_terrain_grass);
        assert_eq!(plan.boost_profile, NetworkBoostProfile::SmoothAntiJitter);
    }

    #[test]
    fn test_smart_plan_mid_range_pc_balances_fps_and_clarity() {
        let mid_pc = HardwareFpsSpecs {
            cpu_brand: "AMD Ryzen 5 5600X 6-Core Processor".to_string(),
            cpu_threads: 12,
            has_avx2: true,
            total_ram_mb: 16384,
            avail_ram_mb: 10000,
            gpu_name: "NVIDIA GeForce GTX 1650".to_string(),
            gpu_vram_mb: 4096,
            gpu_is_dedicated: true,
            gpu_vendor: "NVIDIA".to_string(),
            max_monitor_hz: 120,
            gpu_vendor_id: 0x10DE,
            ..Default::default()
        };
        let plan = SmartFpsOptimizer::compute_plan_for_specs(&mid_pc, &RenderingApi::Direct3D11);
        assert_eq!(plan.tier, HardwarePerfTier::MidRangeGaming);
        assert_eq!(plan.target_fps, 240);
        assert_eq!(plan.texture_quality, TextureQuality::Default);
        assert_eq!(plan.msaa_antialiasing, MsaaLevel::Off);
        assert_eq!(plan.boost_profile, NetworkBoostProfile::CompetitiveHitReg);
    }

    #[test]
    fn test_smart_plan_high_end_rig_uncaps_and_preserves_visuals() {
        let enthusiast = HardwareFpsSpecs {
            cpu_brand: "AMD Ryzen 7 7800X3D 8-Core Processor".to_string(),
            cpu_threads: 16,
            has_avx2: true,
            total_ram_mb: 32768,
            avail_ram_mb: 24000,
            gpu_name: "NVIDIA GeForce RTX 4070 SUPER".to_string(),
            gpu_vram_mb: 12288,
            gpu_is_dedicated: true,
            gpu_vendor: "NVIDIA".to_string(),
            max_monitor_hz: 240,
            gpu_vendor_id: 0x10DE,
            vulkan_api_major: 1,
            vulkan_api_minor: 3,
            vulkan_hw_verified: true,
            ..Default::default()
        };
        let plan = SmartFpsOptimizer::compute_plan_for_specs(&enthusiast, &RenderingApi::Vulkan);
        assert_eq!(plan.tier, HardwarePerfTier::EnthusiastUncapped);
        assert_eq!(plan.target_fps, UNLIMITED_FPS);
        // Preserves Vulkan on dedicated NVIDIA GPU
        assert_eq!(plan.rendering_api, RenderingApi::Vulkan);
        assert_eq!(plan.texture_quality, TextureQuality::Default);
        assert!(!plan.disable_post_fx);
        assert_eq!(plan.boost_profile, NetworkBoostProfile::MaxResponsiveness);
    }

    #[test]
    fn test_apply_and_restore_smart_fps_roundtrip_never_locks_graphics_slider() {
        let mut cfg = AppConfig::default();
        cfg.target_fps = 60;
        cfg.msaa_antialiasing = MsaaLevel::X4;

        let initial_json = r#"{"DFIntTaskSchedulerTargetFps": 60}"#;
        let (plan, optimized_json) =
            SmartFpsOptimizer::apply_smart_maximize_fps(initial_json, &mut cfg)
                .expect("apply should succeed");

        assert!(cfg.target_fps >= 120);
        assert_eq!(cfg.target_fps, plan.target_fps);
        assert!(cfg.smart_fps_backup.is_some());
        assert!(cfg.smart_fps_summary.is_some());
        assert!(!optimized_json.contains("DFIntDebugFRMQualityLevelOverride"));

        let restored_json =
            SmartFpsOptimizer::restore_previous_settings(&optimized_json, &mut cfg)
                .expect("restore should succeed");
        assert_eq!(cfg.target_fps, 60);
        assert_eq!(cfg.msaa_antialiasing, MsaaLevel::X4);
        assert!(cfg.smart_fps_backup.is_none());
        assert!(restored_json.contains("\"DFIntTaskSchedulerTargetFps\": 60"));
    }

    #[test]
    fn test_lossless_smart_fps_preserves_every_visual_setting_and_roundtrips_undo() {
        let laptop = HardwareFpsSpecs {
            cpu_brand: "Intel(R) Core(TM) i3-1005G1 CPU @ 1.20GHz".to_string(),
            cpu_threads: 4,
            has_avx2: true,
            total_ram_mb: 8192,
            avail_ram_mb: 3500,
            gpu_name: "Intel(R) UHD Graphics".to_string(),
            gpu_vram_mb: 128,
            gpu_is_dedicated: false,
            gpu_vendor: "Intel".to_string(),
            max_monitor_hz: 60,
            gpu_vendor_id: 0x8086,
            ..Default::default()
        };
        let mut cfg = AppConfig::default();
        cfg.target_fps = 60;
        cfg.rendering_api = RenderingApi::Direct3D11;
        cfg.lighting_technology = LightingTech::FutureIsBright;
        cfg.texture_quality = TextureQuality::High;
        cfg.msaa_antialiasing = MsaaLevel::X4;
        cfg.disable_post_fx = false;
        cfg.disable_terrain_grass = false;
        cfg.pin_p_cores_enabled = false;
        cfg.sub_ms_timer_enabled = false;
        cfg.gpu_low_latency_enabled = false;

        let initial_json = r#"{"DFIntTaskSchedulerTargetFps": 60}"#;
        let (plan, boosted_json) = SmartFpsOptimizer::apply_lossless_maximize_fps_with_specs(
            initial_json,
            &mut cfg,
            &laptop,
        )
        .expect("lossless maximize should succeed");

        assert_eq!(plan.target_fps, 120);
        assert_eq!(cfg.target_fps, 120);
        // Zero visual downgrades even on an entry/integrated laptop!
        assert_eq!(cfg.rendering_api, RenderingApi::Direct3D11);
        assert_eq!(cfg.lighting_technology, LightingTech::FutureIsBright);
        assert_eq!(cfg.texture_quality, TextureQuality::High);
        assert_eq!(cfg.msaa_antialiasing, MsaaLevel::X4);
        assert!(!cfg.disable_post_fx);
        assert!(!cfg.disable_terrain_grass);
        // All 7 lossless OS/driver knobs enabled
        assert!(cfg.pin_p_cores_enabled);
        assert!(cfg.sub_ms_timer_enabled);
        assert!(cfg.protect_memory_priority);
        assert!(cfg.auto_best_performance_power);
        assert!(cfg.gpu_driver_max_perf_enabled);
        assert!(cfg.gpu_low_latency_enabled);
        assert!(cfg.enforce_dedicated_gpu);
        assert!(!boosted_json.contains("FFlagDisablePostFx"));
        assert!(!boosted_json.contains("FIntFRMMaxGrassDistance"));

        // 1-click Undo restores both original FPS and original lossless knob states
        let _restored = SmartFpsOptimizer::restore_previous_settings(&boosted_json, &mut cfg)
            .expect("restore should succeed");
        assert_eq!(cfg.target_fps, 60);
        assert_eq!(cfg.lighting_technology, LightingTech::FutureIsBright);
        assert_eq!(cfg.texture_quality, TextureQuality::High);
        assert_eq!(cfg.msaa_antialiasing, MsaaLevel::X4);
        assert!(!cfg.pin_p_cores_enabled);
        assert!(!cfg.sub_ms_timer_enabled);
        assert!(!cfg.gpu_low_latency_enabled);
        assert!(cfg.smart_fps_backup.is_none());
    }

    #[test]
    fn test_v040_vrr_low_latency_cap_and_ultra_low_input_lag_preset_roundtrip() {
        // Verify VRR headroom cap across standard monitor refresh rates
        assert_eq!(compute_vrr_low_latency_cap(60), 57);
        assert_eq!(compute_vrr_low_latency_cap(75), 72);
        assert_eq!(compute_vrr_low_latency_cap(120), 116);
        assert_eq!(compute_vrr_low_latency_cap(144), 139);
        assert_eq!(compute_vrr_low_latency_cap(165), 159);
        assert_eq!(compute_vrr_low_latency_cap(240), 232);
        assert_eq!(compute_vrr_low_latency_cap(360), 347);

        let rig_144 = HardwareFpsSpecs {
            cpu_brand: "AMD Ryzen 7 7800X3D".to_string(),
            cpu_threads: 16,
            has_avx2: true,
            total_ram_mb: 32768,
            avail_ram_mb: 22000,
            gpu_name: "NVIDIA GeForce RTX 4070".to_string(),
            gpu_vram_mb: 12288,
            gpu_is_dedicated: true,
            gpu_vendor: "NVIDIA".to_string(),
            max_monitor_hz: 144,
            gpu_vendor_id: 0x10DE,
            vulkan_api_major: 1,
            vulkan_api_minor: 3,
            vulkan_hw_verified: true,
            ..Default::default()
        };

        let mut cfg = AppConfig::default();
        cfg.target_fps = 240;
        cfg.lighting_technology = LightingTech::FutureIsBright;
        cfg.texture_quality = TextureQuality::High;
        cfg.msaa_antialiasing = MsaaLevel::X4;
        cfg.disable_post_fx = false;
        cfg.disable_terrain_grass = false;
        cfg.set_gpu_low_latency_mode(GpuLowLatencyMode::On);
        cfg.disable_mouse_accel_while_playing = false;
        cfg.network_prediction_mode = NetworkPredictionMode::Default;
        cfg.physics_send_rate = PhysicsSendRate::Default;

        let initial_json = r#"{"DFIntTaskSchedulerTargetFps": 240}"#;
        let (plan, updated_json) = SmartFpsOptimizer::apply_ultra_low_input_lag_with_specs(
            initial_json,
            &mut cfg,
            &rig_144,
        )
        .expect("ultra-low input lag preset should succeed");

        assert_eq!(plan.target_fps, 139);
        assert_eq!(cfg.target_fps, 139);
        assert_eq!(cfg.effective_gpu_low_latency_mode(), GpuLowLatencyMode::Ultra);
        assert!(cfg.disable_mouse_accel_while_playing);
        assert!(cfg.vrr_low_latency_cap_enabled);
        assert!(cfg.clean_conflicting_fullscreen_compat);
        assert_eq!(cfg.network_prediction_mode, NetworkPredictionMode::LowLatency);
        assert_eq!(cfg.physics_send_rate, PhysicsSendRate::Hz60);
        // Zero visual downgrades!
        assert_eq!(cfg.lighting_technology, LightingTech::FutureIsBright);
        assert_eq!(cfg.texture_quality, TextureQuality::High);
        assert_eq!(cfg.msaa_antialiasing, MsaaLevel::X4);
        assert!(!cfg.disable_post_fx);
        assert!(!cfg.disable_terrain_grass);
        assert!(updated_json.contains("DFIntClientPacketMaxDelayMs"));
        assert!(updated_json.contains("DFIntS2PhysicsSenderRate"));

        // 1-click Undo restores every single original value cleanly
        let restored_json = SmartFpsOptimizer::restore_previous_settings(&updated_json, &mut cfg)
            .expect("restore should succeed");
        assert_eq!(cfg.target_fps, 240);
        assert_eq!(cfg.effective_gpu_low_latency_mode(), GpuLowLatencyMode::On);
        assert!(!cfg.disable_mouse_accel_while_playing);
        assert!(!cfg.vrr_low_latency_cap_enabled);
        assert_eq!(cfg.network_prediction_mode, NetworkPredictionMode::Default);
        assert_eq!(cfg.physics_send_rate, PhysicsSendRate::Default);
        assert!(!restored_json.contains("DFIntClientPacketMaxDelayMs"));
        assert!(!restored_json.contains("DFIntS2PhysicsSenderRate"));
        assert!(cfg.smart_fps_backup.is_none());
    }

    #[test]
    fn test_unified_max_fps_vulkan_applies_all_optimizations_and_roundtrips_undo() {
        let rig = HardwareFpsSpecs {
            cpu_brand: "AMD Ryzen 7 9800X3D".to_string(),
            cpu_threads: 16,
            has_avx2: true,
            total_ram_mb: 32768,
            avail_ram_mb: 24000,
            gpu_name: "NVIDIA GeForce RTX 5060 Ti".to_string(),
            gpu_vram_mb: 16384,
            gpu_is_dedicated: true,
            gpu_vendor: "NVIDIA".to_string(),
            max_monitor_hz: 165,
            gpu_vendor_id: 0x10DE,
            vulkan_api_major: 1,
            vulkan_api_minor: 3,
            vulkan_hw_verified: true,
            ..Default::default()
        };

        let mut cfg = AppConfig::default();
        cfg.target_fps = 144;
        cfg.rendering_api = RenderingApi::Direct3D11;
        cfg.lighting_technology = LightingTech::FutureIsBright;
        cfg.texture_quality = TextureQuality::High;
        cfg.msaa_antialiasing = MsaaLevel::X2;
        cfg.disable_post_fx = false;
        cfg.disable_terrain_grass = false;
        cfg.disable_crash_handler = false;
        cfg.disable_mouse_accel_while_playing = false;
        cfg.vrr_low_latency_cap_enabled = true; // stale VRR flag must be cleared when uncapped
        cfg.clean_conflicting_fullscreen_compat = false;
        cfg.auto_windows_game_mode = false;
        cfg.vulkan_dxgi_layered_present = false;
        cfg.high_throughput_packets = false;
        cfg.set_gpu_low_latency_mode(GpuLowLatencyMode::Off);
        cfg.custom_flags.insert(
            "FFlagDebugGraphicsPreferD3D11".to_string(),
            serde_json::json!("True"),
        );
        cfg.custom_flags.insert(
            "FFlagDebugGraphicsDisableVulkan".to_string(),
            serde_json::json!("True"),
        );

        let initial_json = r#"{
            "DFIntTaskSchedulerTargetFps": 144,
            "FFlagDebugGraphicsPreferD3D11": "True",
            "FFlagDebugGraphicsDisableVulkan": "True"
        }"#;

        let (plan, updated_json) =
            SmartFpsOptimizer::apply_unified_max_fps_vulkan_with_specs(initial_json, &mut cfg, &rig)
                .expect("unified max FPS vulkan preset must succeed");

        assert_eq!(plan.target_fps, UNLIMITED_FPS);
        assert_eq!(cfg.target_fps, UNLIMITED_FPS);
        assert_eq!(plan.rendering_api, RenderingApi::Vulkan);
        assert_eq!(cfg.rendering_api, RenderingApi::Vulkan);
        assert!(cfg.disable_crash_handler);
        assert!(cfg.disable_mouse_accel_while_playing);
        assert!(!cfg.vrr_low_latency_cap_enabled);
        assert!(cfg.clean_conflicting_fullscreen_compat);
        assert!(cfg.auto_windows_game_mode);
        assert!(cfg.vulkan_dxgi_layered_present);
        assert!(cfg.high_throughput_packets);
        assert!(cfg.pin_p_cores_enabled);
        assert!(cfg.sub_ms_timer_enabled);
        assert!(cfg.protect_memory_priority);
        assert!(cfg.auto_best_performance_power);
        assert!(cfg.gpu_driver_max_perf_enabled);
        assert!(cfg.enforce_dedicated_gpu);
        assert_eq!(cfg.effective_gpu_low_latency_mode(), GpuLowLatencyMode::Ultra);
        assert_eq!(cfg.network_prediction_mode, NetworkPredictionMode::LowLatency);
        assert_eq!(cfg.physics_send_rate, PhysicsSendRate::Hz60);
        assert_eq!(cfg.active_network_boost.as_deref(), Some("MaxResponsiveness"));
        // Native visuals preserved
        assert_eq!(cfg.lighting_technology, LightingTech::FutureIsBright);
        assert_eq!(cfg.texture_quality, TextureQuality::High);
        assert_eq!(cfg.msaa_antialiasing, MsaaLevel::X2);
        assert!(!cfg.disable_post_fx);
        assert!(!cfg.disable_terrain_grass);

        // Generated flags cleanly prefer Vulkan with zero D3D11/CrashDoctor conflicts
        assert!(updated_json.contains("\"DFIntTaskSchedulerTargetFps\": 9999"));
        assert!(updated_json.contains("\"FFlagDebugGraphicsPreferVulkan\": \"True\""));
        assert!(!updated_json.contains("\"FFlagDebugGraphicsPreferD3D11\": \"True\""));
        assert!(
            crate::launcher::crash_doctor::CrashDoctor::diagnose_prelaunch_critical_flags(
                &cfg,
                Some(&updated_json),
            )
            .is_empty(),
            "Unified Max FPS Vulkan must produce zero CrashDoctor critical conflicts"
        );

        // 1-click Undo restores every single original setting cleanly
        let _restored_json = SmartFpsOptimizer::restore_previous_settings(&updated_json, &mut cfg)
            .expect("restore must succeed");
        assert_eq!(cfg.target_fps, 144);
        assert_eq!(cfg.rendering_api, RenderingApi::Direct3D11);
        assert!(!cfg.disable_crash_handler);
        assert!(!cfg.disable_mouse_accel_while_playing);
        assert!(cfg.vrr_low_latency_cap_enabled);
        assert!(!cfg.clean_conflicting_fullscreen_compat);
        assert!(!cfg.auto_windows_game_mode);
        assert!(!cfg.vulkan_dxgi_layered_present);
        assert!(!cfg.high_throughput_packets);
        assert_eq!(cfg.effective_gpu_low_latency_mode(), GpuLowLatencyMode::Off);
        assert!(cfg.smart_fps_backup.is_none());
    }

    #[test]
    fn test_unified_max_fps_falls_back_to_d3d11_without_vulkan_runtime() {
        let software_gpu = HardwareFpsSpecs {
            cpu_brand: "Virtual CPU".to_string(),
            cpu_threads: 4,
            has_avx2: false,
            total_ram_mb: 8192,
            avail_ram_mb: 4096,
            gpu_name: "Microsoft Basic Render Driver".to_string(),
            gpu_vram_mb: 0,
            gpu_is_dedicated: false,
            gpu_vendor: "Generic".to_string(),
            max_monitor_hz: 60,
            gpu_vendor_id: 0x1414,
            ..Default::default()
        };
        assert!(is_software_only_gpu_name(&software_gpu.gpu_name));
        assert!(!vulkan_runtime_supported_for_specs(&software_gpu, true));
        assert!(!vulkan_runtime_supported_for_specs(&software_gpu, false));

        let mut cfg = AppConfig::default();
        let (plan, _) = SmartFpsOptimizer::apply_unified_max_fps_vulkan_with_specs(
            r#"{"DFIntTaskSchedulerTargetFps": 60}"#,
            &mut cfg,
            &software_gpu,
        )
        .expect("fallback plan must succeed");
        assert_eq!(plan.target_fps, UNLIMITED_FPS);
        assert_eq!(plan.rendering_api, RenderingApi::Direct3D11);
        assert!(cfg.disable_crash_handler);
    }

    #[test]
    fn test_recommend_graphics_api_matrix_vulkan_vs_d3d11() {
        let mk_gpu = |name: &str,
                      vendor_id: u32,
                      vram_mb: u32,
                      dedicated: bool,
                      vk_verified: bool,
                      vk_maj: u32,
                      vk_min: u32|
         -> HardwareFpsSpecs {
            HardwareFpsSpecs {
                gpu_name: name.to_string(),
                gpu_vendor_id: vendor_id,
                gpu_vram_mb: vram_mb,
                gpu_is_dedicated: dedicated,
                vulkan_hw_verified: vk_verified,
                vulkan_api_major: vk_maj,
                vulkan_api_minor: vk_min,
                ..Default::default()
            }
        };

        // 1. NVIDIA RTX 4070 (modern Turing+) -> Vulkan
        let rtx_4070 = mk_gpu("NVIDIA GeForce RTX 4070", 0x10DE, 12288, true, true, 1, 3);
        assert_eq!(recommend_graphics_api_for_specs(&rtx_4070).0, RenderingApi::Vulkan);

        // 2. NVIDIA GTX 1660 (Turing 16xx >= 4 GB) -> Vulkan
        let gtx_1660 = mk_gpu("NVIDIA GeForce GTX 1660 SUPER", 0x10DE, 6144, true, true, 1, 3);
        assert_eq!(recommend_graphics_api_for_specs(&gtx_1660).0, RenderingApi::Vulkan);

        // 3. Legacy NVIDIA GTX 970 -> Direct3D11
        let gtx_970 = mk_gpu("NVIDIA GeForce GTX 970", 0x10DE, 4096, true, true, 1, 3);
        let (api_970, reason_970) = recommend_graphics_api_for_specs(&gtx_970);
        assert_eq!(api_970, RenderingApi::Direct3D11);
        assert!(!reason_970.is_empty());

        // Legacy NVIDIA GT/MX -> Direct3D11
        let mx450 = mk_gpu("NVIDIA GeForce MX450", 0x10DE, 2048, true, true, 1, 3);
        assert_eq!(recommend_graphics_api_for_specs(&mx450).0, RenderingApi::Direct3D11);

        // 4. AMD Radeon RX 7800 XT -> Vulkan
        let rx_7800 = mk_gpu("AMD Radeon RX 7800 XT", 0x1002, 16384, true, true, 1, 3);
        assert_eq!(recommend_graphics_api_for_specs(&rx_7800).0, RenderingApi::Vulkan);

        // 5. AMD Radeon 780M RDNA3 iGPU: Vulkan 1.3 -> Vulkan; Vulkan 1.2 -> Direct3D11
        let radeon_780m = mk_gpu("AMD Radeon 780M Graphics", 0x1002, 512, false, true, 1, 3);
        assert_eq!(recommend_graphics_api_for_specs(&radeon_780m).0, RenderingApi::Vulkan);
        let radeon_780m_vk12 = mk_gpu("AMD Radeon 780M Graphics", 0x1002, 512, false, true, 1, 2);
        assert_eq!(
            recommend_graphics_api_for_specs(&radeon_780m_vk12).0,
            RenderingApi::Direct3D11
        );

        // 6. Legacy AMD RX 580 & Vega 8 -> Direct3D11
        let rx_580 = mk_gpu("Radeon RX 580 Series", 0x1002, 8192, true, true, 1, 3);
        assert_eq!(recommend_graphics_api_for_specs(&rx_580).0, RenderingApi::Direct3D11);
        let vega_8 = mk_gpu("AMD Radeon(TM) Vega 8 Graphics", 0x1002, 512, false, true, 1, 3);
        assert_eq!(recommend_graphics_api_for_specs(&vega_8).0, RenderingApi::Direct3D11);

        // 7. Intel Arc A770 (Vulkan 1.3) -> Vulkan; Vulkan 1.2 -> Direct3D11
        let arc_a770 = mk_gpu("Intel(R) Arc(TM) A770 Graphics", 0x8086, 16384, true, true, 1, 3);
        assert_eq!(recommend_graphics_api_for_specs(&arc_a770).0, RenderingApi::Vulkan);
        let arc_vk12 = mk_gpu("Intel(R) Arc(TM) A770 Graphics", 0x8086, 16384, true, true, 1, 2);
        assert_eq!(recommend_graphics_api_for_specs(&arc_vk12).0, RenderingApi::Direct3D11);

        // 8. Intel UHD Graphics 630 -> Direct3D11
        let uhd_630 = mk_gpu("Intel(R) UHD Graphics 630", 0x8086, 128, false, true, 1, 3);
        assert_eq!(recommend_graphics_api_for_specs(&uhd_630).0, RenderingApi::Direct3D11);

        // 9. Microsoft Basic Render Driver -> Direct3D11
        let ms_basic = mk_gpu("Microsoft Basic Render Driver", 0x1414, 0, false, true, 1, 3);
        assert_eq!(recommend_graphics_api_for_specs(&ms_basic).0, RenderingApi::Direct3D11);

        // 10. Missing Vulkan ICD or Vulkan < 1.2 on RTX 4070 -> Direct3D11
        let rtx_no_icd = mk_gpu("NVIDIA GeForce RTX 4070", 0x10DE, 12288, true, false, 0, 0);
        assert_eq!(recommend_graphics_api_for_specs(&rtx_no_icd).0, RenderingApi::Direct3D11);
        let rtx_vk11 = mk_gpu("NVIDIA GeForce RTX 4070", 0x10DE, 12288, true, true, 1, 1);
        assert_eq!(recommend_graphics_api_for_specs(&rtx_vk11).0, RenderingApi::Direct3D11);

        // One-Click Smart FPS plan selects Direct3D11 on UHD 630 while staying uncapped
        let cfg = AppConfig::default();
        let uhd_plan = SmartFpsOptimizer::compute_unified_max_fps_vulkan_plan_for_specs(&uhd_630, &cfg);
        assert_eq!(uhd_plan.target_fps, UNLIMITED_FPS);
        assert_eq!(uhd_plan.rendering_api, RenderingApi::Direct3D11);

        // Verify Vulkan API version bit-decoding helper
        assert_eq!(decode_vulkan_api_version((1 << 22) | (3 << 12) | 280), (1, 3));
        assert_eq!(decode_vulkan_api_version((1 << 22) | (2 << 12)), (1, 2));
        assert_eq!(decode_vulkan_api_version(2 << 22), (2, 0));
    }

    #[test]
    fn test_smart_fps_apply_and_undo_preserves_user_custom_flags() {
        let rig = HardwareFpsSpecs {
            cpu_brand: "AMD Ryzen 7 9800X3D".to_string(),
            cpu_threads: 16,
            has_avx2: true,
            total_ram_mb: 32768,
            avail_ram_mb: 24000,
            gpu_name: "NVIDIA GeForce RTX 4070".to_string(),
            gpu_vram_mb: 12288,
            gpu_is_dedicated: true,
            gpu_vendor: "NVIDIA".to_string(),
            max_monitor_hz: 165,
            gpu_vendor_id: 0x10DE,
            vulkan_api_major: 1,
            vulkan_api_minor: 3,
            vulkan_hw_verified: true,
            ..Default::default()
        };

        let mut cfg = AppConfig::default();
        cfg.target_fps = 120;
        cfg.rendering_api = RenderingApi::Direct3D11;
        cfg.custom_flags.insert(
            "FIntUserCustomCameraTest".to_string(),
            serde_json::json!(42),
        );
        cfg.custom_flags.insert(
            "FFlagDebugGraphicsDisableVulkan".to_string(),
            serde_json::json!("True"),
        );
        let original_custom_flags = cfg.custom_flags.clone();

        let initial_json = r#"{
            "DFIntTaskSchedulerTargetFps": 120,
            "FIntUserCustomCameraTest": 42,
            "FFlagDebugGraphicsDisableVulkan": "True"
        }"#;

        let (_plan, applied_json) =
            SmartFpsOptimizer::apply_unified_max_fps_vulkan_with_specs(initial_json, &mut cfg, &rig)
                .expect("apply should succeed");

        // Backup must capture exact pre-apply custom_flags
        assert_eq!(
            cfg.smart_fps_backup
                .as_ref()
                .and_then(|b| b.custom_flags.as_ref()),
            Some(&original_custom_flags)
        );
        // Apply scrubbed conflicting DisableVulkan while switching to Vulkan
        assert!(!cfg.custom_flags.contains_key("FFlagDebugGraphicsDisableVulkan"));

        // Undo must restore ALL original custom_flags cleanly (both user flags & scrubbed flags)
        let restored_json =
            SmartFpsOptimizer::restore_previous_settings(&applied_json, &mut cfg)
                .expect("restore should succeed");
        assert_eq!(cfg.custom_flags, original_custom_flags);
        assert!(restored_json.contains("\"FIntUserCustomCameraTest\": 42"));
        assert!(cfg.smart_fps_backup.is_none());
    }
}
