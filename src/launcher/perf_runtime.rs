//! Zero-Downgrade Deterministic Runtime Optimizer (`perf_runtime`)
//!
//! Provides strictly visually-lossless, anti-cheat-safe Windows runtime tuning for both
//! `RobloxPlayerBeta.exe` and `RobloxStudioBeta.exe`:
//!   1. Hybrid CPU P-Core & Asymmetric AMD X3D V-Cache CCD Soft Pinning (`SetProcessDefaultCpuSets`)
//!   2. Sub-Millisecond Kernel Timer (`0.500ms` via `NtSetTimerResolution`) + Windows 11 Watcher Self-Opt-Out
//!   3. Working-Set Memory Priority Protection (`ProcessMemoryPriority = MEMORY_PRIORITY_NORMAL`)
//!   4. Crash-Safe Session-Scoped Windows "Best Performance" Power Mode (AC-Power-Only, Auto-Restore)
//!   5. Read-Only Windows 11 Timer / Game Mode / Shader Cache Diagnostics
//!
//! All Win10/11-specific Win32/NT APIs are dynamically resolved via `GetProcAddress` so the binary
//! remains 100% compatible with Windows 7 / 8 / 8.1 / 10 / 11 with zero new Cargo dependencies.

use std::collections::{BTreeMap, BTreeSet};
#[cfg(windows)]
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuSetEntry {
    pub id: u32,
    pub group: u16,
    pub logical_index: u8,
    pub core_index: u8,
    pub last_level_cache_index: u8,
    pub efficiency_class: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CpuPinStrategy {
    /// Hybrid CPU (Intel P-core / E-core or asymmetric efficiency classes): soft-pin to max-efficiency P-cores.
    PinToPerformanceCores {
        p_core_ids: Vec<u32>,
        p_logical_count: usize,
        e_logical_count: usize,
    },
    /// Multi-CCD asymmetric L3 cache CPU (e.g., AMD Ryzen X3D with 96MB vs 32MB L3): soft-pin to V-Cache CCD.
    PinToVcacheCcd {
        vcache_ids: Vec<u32>,
        vcache_l3_mb: u32,
        other_l3_mb: u32,
    },
    /// Homogeneous single-tier CPU (all cores equal efficiency & L3): leave Windows scheduler unrestricted.
    UniformNoPin { logical_count: usize },
}

impl CpuPinStrategy {
    pub fn target_cpu_set_ids(&self) -> Option<&[u32]> {
        match self {
            CpuPinStrategy::PinToPerformanceCores { p_core_ids, .. } if !p_core_ids.is_empty() => {
                Some(p_core_ids)
            }
            CpuPinStrategy::PinToVcacheCcd { vcache_ids, .. } if !vcache_ids.is_empty() => {
                Some(vcache_ids)
            }
            _ => None,
        }
    }

    pub fn summary_label(&self) -> String {
        match self {
            CpuPinStrategy::PinToPerformanceCores {
                p_logical_count,
                e_logical_count,
                ..
            } => format!(
                "Hybrid ({}P + {}E threads -> Pin to P-Cores)",
                p_logical_count, e_logical_count
            ),
            CpuPinStrategy::PinToVcacheCcd {
                vcache_ids,
                vcache_l3_mb,
                other_l3_mb,
            } => format!(
                "Asymmetric X3D ({}MB vs {}MB L3 -> Pin {} threads to V-Cache CCD)",
                vcache_l3_mb,
                other_l3_mb,
                vcache_ids.len()
            ),
            CpuPinStrategy::UniformNoPin { logical_count } => {
                format!("Uniform ({} threads -> All Cores Optimal)", logical_count)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CpuTopologyReport {
    pub strategy: CpuPinStrategy,
    pub total_logical_processors: usize,
    pub distinct_llc_count: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TimerDiagnostics {
    pub supported: bool,
    pub current_ms: f64,
    pub min_ms: f64,
    pub max_ms: f64,
    pub global_timer_requests_enabled: Option<bool>,
    pub windows_game_mode_enabled: Option<bool>,
}

impl Default for TimerDiagnostics {
    fn default() -> Self {
        Self {
            supported: false,
            current_ms: 15.625,
            min_ms: 0.5,
            max_ms: 15.625,
            global_timer_requests_enabled: None,
            windows_game_mode_enabled: None,
        }
    }
}

/// Pure deterministic CPU topology classifier (zero OS side effects; directly unit-testable).
///
/// Rules:
/// - If cores expose multiple `efficiency_class` tiers (e.g., Intel Alder/Raptor/Arrow Lake P+E),
///   pin softly to all logical threads with `efficiency_class == max_eff`.
/// - Otherwise, if multiple distinct L3 caches exist and one cache has strictly larger size
///   (e.g., AMD Ryzen 9 7950X3D / 9950X3D 3D V-Cache CCD vs frequency CCD), pin softly to the
///   largest-L3 CCD to eliminate cross-CCD Infinity Fabric latency.
/// - Otherwise (homogeneous CPU or symmetric dual-CCD), do not restrict scheduler threads.
pub fn classify_cpu_sets(
    entries: &[CpuSetEntry],
    l3_sizes_by_cache_key: &[((u16, u8), u32)],
) -> CpuPinStrategy {
    let valid: Vec<CpuSetEntry> = entries.iter().copied().filter(|e| e.id != 0).collect();
    if valid.is_empty() {
        return CpuPinStrategy::UniformNoPin { logical_count: 0 };
    }

    let min_eff = valid.iter().map(|e| e.efficiency_class).min().unwrap_or(0);
    let max_eff = valid.iter().map(|e| e.efficiency_class).max().unwrap_or(0);

    if max_eff > min_eff {
        let mut p_core_ids: Vec<u32> = valid
            .iter()
            .filter(|e| e.efficiency_class == max_eff)
            .map(|e| e.id)
            .collect();
        p_core_ids.sort_unstable();
        p_core_ids.dedup();
        let p_logical_count = p_core_ids.len();
        let e_logical_count = valid.len().saturating_sub(p_logical_count);
        if p_logical_count >= 2 && e_logical_count > 0 {
            return CpuPinStrategy::PinToPerformanceCores {
                p_core_ids,
                p_logical_count,
                e_logical_count,
            };
        }
    }

    // Check asymmetric multi-CCD L3 cache (AMD X3D dual-CCD)
    let mut cache_size_map: BTreeMap<(u16, u8), u32> = BTreeMap::new();
    for &(key, bytes) in l3_sizes_by_cache_key {
        if bytes > 0 {
            let entry = cache_size_map.entry(key).or_insert(0);
            if bytes > *entry {
                *entry = bytes;
            }
        }
    }
    let distinct_llcs: BTreeSet<(u16, u8)> = valid
        .iter()
        .map(|e| (e.group, e.last_level_cache_index))
        .collect();

    if distinct_llcs.len() >= 2 && cache_size_map.len() >= 2 {
        let mut ranked: Vec<((u16, u8), u32)> = distinct_llcs
            .iter()
            .filter_map(|k| cache_size_map.get(k).map(|&sz| (*k, sz)))
            .collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        if ranked.len() >= 2 && ranked[0].1 > ranked[1].1 {
            let best_key = ranked[0].0;
            let mut vcache_ids: Vec<u32> = valid
                .iter()
                .filter(|e| (e.group, e.last_level_cache_index) == best_key)
                .map(|e| e.id)
                .collect();
            vcache_ids.sort_unstable();
            vcache_ids.dedup();
            if vcache_ids.len() >= 4 {
                let vcache_l3_mb = (ranked[0].1 / (1024 * 1024)).max(1);
                let other_l3_mb = (ranked[1].1 / (1024 * 1024)).max(1);
                return CpuPinStrategy::PinToVcacheCcd {
                    vcache_ids,
                    vcache_l3_mb,
                    other_l3_mb,
                };
            }
        }
    }

    CpuPinStrategy::UniformNoPin {
        logical_count: valid.len(),
    }
}

/// Pure deterministic clamping of requested sub-millisecond Windows timer resolution (in 100-ns units).
/// Targets `5000` (0.500 ms) clamped strictly inside the hardware's `[min_100ns .. max_100ns]` bounds.
pub fn compute_target_timer_resolution_100ns(min_100ns: u32, max_100ns: u32) -> u32 {
    let hw_min = min_100ns.max(5_000);
    let hw_max = max_100ns.max(hw_min);
    5_000_u32.clamp(hw_min, hw_max)
}

/// Pure AC-power policy gate for temporary Windows "Best Performance" power mode.
/// Returns `true` only when enabled AND not running on laptop battery (`on_ac_power != Some(false)`).
pub fn should_engage_best_performance_power(enabled: bool, on_ac_power: Option<bool>) -> bool {
    enabled && on_ac_power != Some(false)
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WinGuid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

/// Windows 10/11 "Best Performance" power mode overlay (`DED574B5-45A0-4F42-8737-46345C09C238`).
pub const GUID_OVERLAY_BEST_PERFORMANCE: WinGuid = WinGuid {
    data1: 0xDED574B5,
    data2: 0x45A0,
    data3: 0x4F42,
    data4: [0x87, 0x37, 0x46, 0x34, 0x5C, 0x09, 0xC2, 0x38],
};

/// Standard Windows "Balanced" base power scheme (`381B4222-F694-41F0-9685-FF5BB260DF2E`).
/// Windows 10/11 power mode overlays apply ONLY when Balanced is the active base scheme.
pub const GUID_BALANCED_POWER_SCHEME: WinGuid = WinGuid {
    data1: 0x381B4222,
    data2: 0xF694,
    data3: 0x41F0,
    data4: [0x96, 0x85, 0xFF, 0x5B, 0xB2, 0x60, 0xDF, 0x2E],
};

/// Standard Windows "Power Saver" base power scheme (`A1841308-3541-4FAB-BC81-F71556F20B4A`).
pub const GUID_POWER_SAVER_SCHEME: WinGuid = WinGuid {
    data1: 0xA1841308,
    data2: 0x3541,
    data3: 0x4FAB,
    data4: [0xBC, 0x81, 0xF7, 0x15, 0x56, 0xF2, 0x0B, 0x4A],
};

/// Classic Windows "High Performance" power scheme (`8C5E7FDA-E8BF-4A96-9A85-A6E23A8C635C`).
pub const GUID_MIN_POWER_SAVINGS: WinGuid = WinGuid {
    data1: 0x8C5E7FDA,
    data2: 0xE8BF,
    data3: 0x4A96,
    data4: [0x9A, 0x85, 0xA6, 0xE2, 0x3A, 0x8C, 0x63, 0x5C],
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PowerModeAction {
    UseBalancedOverlay,
    SwitchPowerSaverToHighPerf,
    LeaveUntouched,
}

/// Pure policy classifier for the active Windows base power scheme:
/// - Balanced -> use Windows 10/11 overlay APIs (`PowerGetActualOverlayScheme` / `PowerSetActiveOverlayScheme`)
/// - Power Saver -> temporarily switch to High Performance (`GUID_MIN_POWER_SAVINGS`)
/// - Custom plans (e.g., Atlas Power Scheme), High Performance, Ultimate Performance -> leave completely untouched
pub(crate) fn classify_active_power_scheme(active_scheme: &WinGuid) -> PowerModeAction {
    if *active_scheme == GUID_BALANCED_POWER_SCHEME {
        PowerModeAction::UseBalancedOverlay
    } else if *active_scheme == GUID_POWER_SAVER_SCHEME {
        PowerModeAction::SwitchPowerSaverToHighPerf
    } else {
        PowerModeAction::LeaveUntouched
    }
}

/// Returns `true` when an AC-engaged overlay restoration must be deferred because the host laptop
/// is currently unplugged on DC battery (avoiding clobbering the user's DC overlay or leaking AC state).
pub(crate) fn should_defer_ac_overlay_restore(
    has_saved_overlay: bool,
    on_ac_power: Option<bool>,
) -> bool {
    has_saved_overlay && on_ac_power == Some(false)
}

pub fn format_win_guid(g: &WinGuid) -> String {
    format!(
        "{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
        g.data1,
        g.data2,
        g.data3,
        g.data4[0],
        g.data4[1],
        g.data4[2],
        g.data4[3],
        g.data4[4],
        g.data4[5],
        g.data4[6],
        g.data4[7]
    )
}

pub fn parse_win_guid(raw: &str) -> Option<WinGuid> {
    let clean: String = raw
        .trim()
        .trim_matches(|c| c == '{' || c == '}')
        .chars()
        .filter(|c| *c != '-')
        .collect();
    if clean.len() != 32 || !clean.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let data1 = u32::from_str_radix(&clean[0..8], 16).ok()?;
    let data2 = u16::from_str_radix(&clean[8..12], 16).ok()?;
    let data3 = u16::from_str_radix(&clean[12..16], 16).ok()?;
    let mut data4 = [0u8; 8];
    for (i, slot) in data4.iter_mut().enumerate() {
        let off = 16 + i * 2;
        *slot = u8::from_str_radix(&clean[off..off + 2], 16).ok()?;
    }
    Some(WinGuid {
        data1,
        data2,
        data3,
        data4,
    })
}

static CACHED_CPU_TOPOLOGY: OnceLock<CpuTopologyReport> = OnceLock::new();

/// Queries and caches host CPU topology (hybrid P/E cores & L3 cache layout) once per process.
pub fn detect_cpu_topology() -> &'static CpuTopologyReport {
    CACHED_CPU_TOPOLOGY.get_or_init(probe_cpu_topology_uncached)
}

/// Returns the cached logical processor count for the host machine (always >= 1).
#[allow(dead_code)]
pub fn logical_processor_count() -> usize {
    let n = detect_cpu_topology().total_logical_processors;
    if n > 0 {
        n
    } else {
        std::thread::available_parallelism()
            .map(|p| p.get())
            .unwrap_or(1)
    }
}

fn probe_cpu_topology_uncached() -> CpuTopologyReport {
    #[cfg(windows)]
    {
        let entries = query_windows_cpu_sets();
        if !entries.is_empty() {
            let l3_sizes = query_windows_l3_cache_sizes(&entries);
            let distinct_llc_count = entries
                .iter()
                .map(|e| (e.group, e.last_level_cache_index))
                .collect::<BTreeSet<_>>()
                .len();
            let strategy = classify_cpu_sets(&entries, &l3_sizes);
            return CpuTopologyReport {
                strategy,
                total_logical_processors: entries.len(),
                distinct_llc_count,
            };
        }
    }

    let logical = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    CpuTopologyReport {
        strategy: CpuPinStrategy::UniformNoPin {
            logical_count: logical,
        },
        total_logical_processors: logical,
        distinct_llc_count: 1,
    }
}

#[cfg(windows)]
fn query_windows_cpu_sets() -> Vec<CpuSetEntry> {
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    use windows_sys::Win32::System::SystemInformation::SYSTEM_CPU_SET_INFORMATION;

    type GetSystemCpuSetInformationFn = unsafe extern "system" fn(
        information: *mut SYSTEM_CPU_SET_INFORMATION,
        buffer_length: u32,
        returned_length: *mut u32,
        process: HANDLE,
        flags: u32,
    ) -> i32;

    unsafe {
        let k32 = GetModuleHandleA(b"kernel32.dll\0".as_ptr());
        if k32.is_null() {
            return Vec::new();
        }
        let Some(proc_addr) = GetProcAddress(k32, b"GetSystemCpuSetInformation\0".as_ptr()) else {
            return Vec::new();
        };
        let get_cpu_sets: GetSystemCpuSetInformationFn = std::mem::transmute(proc_addr);

        let mut needed: u32 = 0;
        let _ = get_cpu_sets(
            std::ptr::null_mut(),
            0,
            &mut needed,
            std::ptr::null_mut(),
            0,
        );
        if needed == 0 || needed > 4 * 1024 * 1024 {
            return Vec::new();
        }

        let mut buf = vec![0u8; needed as usize];
        let ok = get_cpu_sets(
            buf.as_mut_ptr() as *mut SYSTEM_CPU_SET_INFORMATION,
            needed,
            &mut needed,
            std::ptr::null_mut(),
            0,
        );
        if ok == 0 {
            return Vec::new();
        }

        let mut out = Vec::new();
        let mut offset = 0usize;
        let limit = (needed as usize).min(buf.len());
        let min_entry_size = std::mem::size_of::<SYSTEM_CPU_SET_INFORMATION>();

        while offset + min_entry_size <= limit {
            let info = std::ptr::read_unaligned(
                buf.as_ptr().add(offset) as *const SYSTEM_CPU_SET_INFORMATION
            );
            let step = info.Size as usize;
            if step == 0 || offset + step > limit {
                break;
            }
            // CpuSetInformation = 0
            if info.Type == 0 {
                let cs = info.Anonymous.CpuSet;
                out.push(CpuSetEntry {
                    id: cs.Id,
                    group: cs.Group,
                    logical_index: cs.LogicalProcessorIndex,
                    core_index: cs.CoreIndex,
                    last_level_cache_index: cs.LastLevelCacheIndex,
                    efficiency_class: cs.EfficiencyClass,
                });
            }
            offset += step;
        }
        out
    }
}

#[cfg(windows)]
fn parse_windows_l3_cache_buffer(
    buf: &[u8],
    entries: &[CpuSetEntry],
) -> Vec<((u16, u8), u32)> {
    use windows_sys::Win32::System::SystemInformation::{
        RelationCache, CACHE_RELATIONSHIP, GROUP_AFFINITY,
    };

    let mut out = Vec::new();
    let limit = buf.len();
    let min_cache_record = 8 + std::mem::size_of::<CACHE_RELATIONSHIP>();
    let ga_size = std::mem::size_of::<GROUP_AFFINITY>();
    let ga_base_rel = min_cache_record - ga_size;

    let mut offset = 0usize;
    while offset + 8 <= limit {
        let rel = i32::from_ne_bytes([
            buf[offset],
            buf[offset + 1],
            buf[offset + 2],
            buf[offset + 3],
        ]);
        let size = u32::from_ne_bytes([
            buf[offset + 4],
            buf[offset + 5],
            buf[offset + 6],
            buf[offset + 7],
        ]) as usize;
        if size < 8 || offset.saturating_add(size) > limit {
            break;
        }
        if rel == RelationCache && size >= min_cache_record {
            // Read CACHE_RELATIONSHIP directly at offset + 8 (56B total on x64 vs 80B full union)
            // so single-group AMD X3D L3 records are parsed safely without heap over-read UB.
            let cache = unsafe {
                std::ptr::read_unaligned(
                    buf.as_ptr().add(offset + 8) as *const CACHE_RELATIONSHIP
                )
            };
            if cache.Level == 3 && cache.CacheSize > 0 {
                let group_count = (cache.GroupCount as usize).max(1);
                for g_idx in 0..group_count {
                    let Some(rel_start) = ga_base_rel.checked_add(g_idx.saturating_mul(ga_size))
                    else {
                        break;
                    };
                    let Some(rel_end) = rel_start.checked_add(ga_size) else {
                        break;
                    };
                    if rel_end > size || offset.saturating_add(rel_end) > limit {
                        break;
                    }
                    let ga = unsafe {
                        std::ptr::read_unaligned(
                            buf.as_ptr().add(offset + rel_start) as *const GROUP_AFFINITY
                        )
                    };
                    let mask = ga.Mask;
                    let group = ga.Group;
                    for e in entries {
                        if e.group == group && (e.logical_index as u32) < usize::BITS {
                            if (mask & (1usize << e.logical_index)) != 0 {
                                out.push(((e.group, e.last_level_cache_index), cache.CacheSize));
                            }
                        }
                    }
                }
            }
        }
        offset += size;
    }
    out
}

#[cfg(windows)]
fn query_windows_l3_cache_sizes(entries: &[CpuSetEntry]) -> Vec<((u16, u8), u32)> {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    use windows_sys::Win32::System::SystemInformation::{
        RelationCache, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
    };

    type GetLogicalProcessorInformationExFn = unsafe extern "system" fn(
        relationship_type: i32,
        buffer: *mut SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
        returned_length: *mut u32,
    ) -> i32;

    unsafe {
        let k32 = GetModuleHandleA(b"kernel32.dll\0".as_ptr());
        if k32.is_null() {
            return Vec::new();
        }
        let Some(proc_addr) = GetProcAddress(k32, b"GetLogicalProcessorInformationEx\0".as_ptr())
        else {
            return Vec::new();
        };
        let get_lpi: GetLogicalProcessorInformationExFn = std::mem::transmute(proc_addr);

        let mut needed: u32 = 0;
        let _ = get_lpi(RelationCache, std::ptr::null_mut(), &mut needed);
        if needed == 0 || needed > 4 * 1024 * 1024 {
            return Vec::new();
        }

        let mut buf = vec![0u8; needed as usize];
        if get_lpi(
            RelationCache,
            buf.as_mut_ptr() as *mut SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
            &mut needed,
        ) == 0
        {
            return Vec::new();
        }

        let limit = (needed as usize).min(buf.len());
        parse_windows_l3_cache_buffer(&buf[..limit], entries)
    }
}

#[cfg(windows)]
pub(crate) type SetProcessInformationFn = unsafe extern "system" fn(
    h_process: windows_sys::Win32::Foundation::HANDLE,
    process_information_class: i32,
    process_information: *const core::ffi::c_void,
    process_information_size: u32,
) -> i32;

#[cfg(windows)]
pub(crate) fn cached_set_process_information() -> Option<SetProcessInformationFn> {
    static FN: OnceLock<Option<SetProcessInformationFn>> = OnceLock::new();
    *FN.get_or_init(|| unsafe {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
        let k32 = GetModuleHandleA(b"kernel32.dll\0".as_ptr());
        if k32.is_null() {
            return None;
        }
        GetProcAddress(k32, b"SetProcessInformation\0".as_ptr())
            .map(|p| std::mem::transmute::<_, SetProcessInformationFn>(p))
    })
}

#[cfg(windows)]
type SetProcessDefaultCpuSetsFn = unsafe extern "system" fn(
    process: windows_sys::Win32::Foundation::HANDLE,
    cpu_set_ids: *const u32,
    cpu_set_id_count: u32,
) -> i32;

#[cfg(windows)]
fn cached_set_process_default_cpu_sets() -> Option<SetProcessDefaultCpuSetsFn> {
    static FN: OnceLock<Option<SetProcessDefaultCpuSetsFn>> = OnceLock::new();
    *FN.get_or_init(|| unsafe {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
        let k32 = GetModuleHandleA(b"kernel32.dll\0".as_ptr());
        if k32.is_null() {
            return None;
        }
        GetProcAddress(k32, b"SetProcessDefaultCpuSets\0".as_ptr())
            .map(|p| std::mem::transmute::<_, SetProcessDefaultCpuSetsFn>(p))
    })
}

/// Applies Windows 10/11 soft CPU Set pinning (P-cores on hybrid CPUs or V-Cache CCD on asymmetric X3D)
/// directly onto an already-open process handle (`PROCESS_SET_LIMITED_INFORMATION` or higher) using
/// cached [`detect_cpu_topology()`]. Safely no-ops on homogeneous CPUs or under test harnesses.
#[cfg(windows)]
pub fn apply_cpu_set_pinning_on_handle(
    handle: windows_sys::Win32::Foundation::HANDLE,
) -> bool {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;

    if handle.is_null()
        || handle == INVALID_HANDLE_VALUE
        || crate::launcher::process::is_test_safety_guard_active()
        || crate::launcher::gpu_driver::is_test_harness_active()
    {
        return false;
    }

    let topo = detect_cpu_topology();
    let Some(ids) = topo.strategy.target_cpu_set_ids() else {
        return false;
    };
    let Some(set_cpu_sets) = cached_set_process_default_cpu_sets() else {
        return false;
    };

    unsafe { set_cpu_sets(handle, ids.as_ptr(), ids.len() as u32) != 0 }
}

/// Clears process-default soft CPU Set pinning (`SetProcessDefaultCpuSets(h, NULL, 0)`) on an
/// already-open handle (`PROCESS_SET_LIMITED_INFORMATION` or higher) when toggled off mid-session.
#[cfg(windows)]
pub(crate) fn clear_cpu_set_pinning_on_handle(
    handle: windows_sys::Win32::Foundation::HANDLE,
) -> bool {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;

    if handle.is_null()
        || handle == INVALID_HANDLE_VALUE
        || crate::launcher::process::is_test_safety_guard_active()
        || crate::launcher::gpu_driver::is_test_harness_active()
    {
        return false;
    }

    let Some(set_cpu_sets) = cached_set_process_default_cpu_sets() else {
        return false;
    };

    unsafe { set_cpu_sets(handle, std::ptr::null(), 0) != 0 }
}

/// Safe non-Windows stub for [`apply_cpu_set_pinning_on_handle`].
#[cfg(not(windows))]
pub fn apply_cpu_set_pinning_on_handle(_handle: *mut core::ffi::c_void) -> bool {
    false
}

/// Applies Windows 10/11 soft CPU Set pinning (P-cores on hybrid CPUs or V-Cache CCD on asymmetric X3D)
/// to a target PID using `OpenProcess(PROCESS_SET_LIMITED_INFORMATION)` + [`apply_cpu_set_pinning_on_handle`].
/// Safely no-ops on homogeneous CPUs, disabled configs, or test harnesses.
#[allow(dead_code)]
pub fn apply_cpu_set_pinning_to_pid(pid: u32, enabled: bool) -> bool {
    if !enabled
        || pid == 0
        || pid == 4
        || crate::launcher::process::is_test_safety_guard_active()
        || crate::launcher::gpu_driver::is_test_harness_active()
    {
        return false;
    }

    let topo = detect_cpu_topology();
    if topo.strategy.target_cpu_set_ids().is_none() {
        return false;
    }

    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_SET_LIMITED_INFORMATION,
        };

        if cached_set_process_default_cpu_sets().is_none() {
            return false;
        }

        let handle = OpenProcess(PROCESS_SET_LIMITED_INFORMATION, 0, pid);
        if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
            let ok = apply_cpu_set_pinning_on_handle(handle);
            CloseHandle(handle);
            return ok;
        }
    }

    false
}

/// Applies a Windows Memory Manager working-set priority level (`ProcessMemoryPriority = 0`)
/// to a process handle (e.g., `1` = VERY_LOW, `2` = LOW, `5` = NORMAL).
#[cfg(windows)]
pub(crate) unsafe fn apply_memory_priority_on_handle(
    handle: windows_sys::Win32::Foundation::HANDLE,
    memory_priority: u32,
) -> bool {
    #[repr(C)]
    struct MemoryPriorityInfo {
        memory_priority: u32,
    }

    if let Some(set_proc_info) = cached_set_process_information() {
        // ProcessMemoryPriority = 0
        let mem_info = MemoryPriorityInfo { memory_priority };
        return set_proc_info(
            handle,
            0,
            &mem_info as *const _ as *const core::ffi::c_void,
            std::mem::size_of::<MemoryPriorityInfo>() as u32,
        ) != 0;
    }
    false
}

/// Protects a process handle from background Windows Memory Manager working-set trimming
/// (`ProcessMemoryPriority = 0`, `MEMORY_PRIORITY_NORMAL = 5`).
#[cfg(windows)]
pub(crate) unsafe fn apply_memory_priority_normal_on_handle(
    handle: windows_sys::Win32::Foundation::HANDLE,
) -> bool {
    apply_memory_priority_on_handle(handle, 5)
}

/// `PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION` (`0x4`) only - ensures Windows 11 honors
/// OxideStrap's 0.5ms kernel timer request without asserting `EXECUTION_SPEED` (`0x1`) HighQoS
/// P-core scheduling on the background `--watch` process.
pub(crate) const WATCHER_TIMER_THROTTLING_CONTROL_MASK: u32 = 0x4;

/// Opts the CURRENT OxideStrap process (e.g., windowless `--watch` / `--watch --studio`) out of
/// Windows 11 `PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION` so our timer resolution requests
/// are never silently ignored while running in the background.
pub fn opt_out_current_process_timer_throttling() -> bool {
    if crate::launcher::gpu_driver::is_test_harness_active() {
        return false;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::GetCurrentProcess;

        #[repr(C)]
        struct ProcessPowerThrottlingState {
            version: u32,
            control_mask: u32,
            state_mask: u32,
        }

        if let Some(set_proc_info) = cached_set_process_information() {
            let timer_opt_out = ProcessPowerThrottlingState {
                version: 1,
                control_mask: WATCHER_TIMER_THROTTLING_CONTROL_MASK,
                state_mask: 0,
            };
            return set_proc_info(
                GetCurrentProcess(),
                4,
                &timer_opt_out as *const _ as *const core::ffi::c_void,
                std::mem::size_of::<ProcessPowerThrottlingState>() as u32,
            ) != 0;
        }
    }
    false
}

#[derive(Debug, Default)]
struct SubMsTimerState {
    refs: usize,
    active_target_100ns: u32,
}

static SUB_MS_TIMER_STATE: Mutex<SubMsTimerState> = Mutex::new(SubMsTimerState {
    refs: 0,
    active_target_100ns: 0,
});

/// Requests hardware-clamped `0.500ms` (`5000` 100-ns units) kernel timer precision via `ntdll!NtSetTimerResolution`
/// after opting the current process out of Windows 11 `IGNORE_TIMER_RESOLUTION`.
/// Serialized under a `Mutex` so failed `NtQueryTimerResolution`/`NtSetTimerResolution` calls never
/// leak a refcount and concurrent callers never observe `active_target_100ns == 0`.
pub fn enable_sub_ms_timer() -> Option<u32> {
    if crate::launcher::gpu_driver::is_test_harness_active() {
        return None;
    }
    let _ = opt_out_current_process_timer_throttling();

    let mut state = SUB_MS_TIMER_STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if state.refs > 0 {
        state.refs = state.refs.saturating_add(1);
        return if state.active_target_100ns > 0 {
            Some(state.active_target_100ns)
        } else {
            None
        };
    }

    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

        type NtQueryTimerResolutionFn = unsafe extern "system" fn(*mut u32, *mut u32, *mut u32) -> i32;
        type NtSetTimerResolutionFn = unsafe extern "system" fn(u32, u8, *mut u32) -> i32;

        let ntdll = GetModuleHandleA(b"ntdll.dll\0".as_ptr());
        if ntdll.is_null() {
            return None;
        }
        let Some(q_addr) = GetProcAddress(ntdll, b"NtQueryTimerResolution\0".as_ptr()) else {
            return None;
        };
        let Some(s_addr) = GetProcAddress(ntdll, b"NtSetTimerResolution\0".as_ptr()) else {
            return None;
        };

        let nt_query: NtQueryTimerResolutionFn = std::mem::transmute(q_addr);
        let nt_set: NtSetTimerResolutionFn = std::mem::transmute(s_addr);

        let mut max_res: u32 = 156_250;
        let mut min_res: u32 = 5_000;
        let mut cur_res: u32 = 156_250;
        if nt_query(&mut max_res, &mut min_res, &mut cur_res) == 0 {
            let desired = compute_target_timer_resolution_100ns(min_res, max_res);
            let mut actual: u32 = 0;
            if nt_set(desired, 1, &mut actual) == 0 {
                state.refs = 1;
                state.active_target_100ns = desired;
                return Some(actual);
            }
        }
    }
    None
}

/// Releases the sub-millisecond timer request when refcount drops to zero.
pub fn disable_sub_ms_timer() {
    if crate::launcher::gpu_driver::is_test_harness_active() {
        return;
    }
    let mut state = SUB_MS_TIMER_STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if state.refs == 0 {
        return;
    }
    state.refs -= 1;
    if state.refs == 0 {
        let target = state.active_target_100ns;
        state.active_target_100ns = 0;
        #[cfg(windows)]
        if target > 0 {
            unsafe {
                use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

                type NtSetTimerResolutionFn = unsafe extern "system" fn(u32, u8, *mut u32) -> i32;
                let ntdll = GetModuleHandleA(b"ntdll.dll\0".as_ptr());
                if !ntdll.is_null() {
                    if let Some(s_addr) = GetProcAddress(ntdll, b"NtSetTimerResolution\0".as_ptr()) {
                        let nt_set: NtSetTimerResolutionFn = std::mem::transmute(s_addr);
                        let mut actual: u32 = 0;
                        let _ = nt_set(target, 0, &mut actual);
                    }
                }
            }
        }
        #[cfg(not(windows))]
        let _ = target;
    }
}

/// Read-only diagnostics for Windows timer resolution, `GlobalTimerResolutionRequests` (HKLM),
/// and Windows Game Mode (`HKCU\Software\Microsoft\GameBar\AutoGameModeEnabled`).
pub fn query_timer_diagnostics() -> TimerDiagnostics {
    let mut diag = TimerDiagnostics::default();

    #[cfg(windows)]
    unsafe {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
        use windows_sys::Win32::System::Registry::{
            RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
            HKEY_LOCAL_MACHINE, KEY_READ, REG_DWORD,
        };

        type NtQueryTimerResolutionFn = unsafe extern "system" fn(*mut u32, *mut u32, *mut u32) -> i32;
        let ntdll = GetModuleHandleA(b"ntdll.dll\0".as_ptr());
        if !ntdll.is_null() {
            if let Some(q_addr) = GetProcAddress(ntdll, b"NtQueryTimerResolution\0".as_ptr()) {
                let nt_query: NtQueryTimerResolutionFn = std::mem::transmute(q_addr);
                let mut max_res: u32 = 0;
                let mut min_res: u32 = 0;
                let mut cur_res: u32 = 0;
                if nt_query(&mut max_res, &mut min_res, &mut cur_res) == 0 && max_res > 0 {
                    diag.supported = true;
                    diag.current_ms = cur_res as f64 / 10_000.0;
                    diag.min_ms = min_res as f64 / 10_000.0;
                    diag.max_ms = max_res as f64 / 10_000.0;
                }
            }
        }

        let read_dword = |root: HKEY, subkey: &str, name: &str| -> Option<u32> {
            let sub_w: Vec<u16> = OsStr::new(subkey)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let val_w: Vec<u16> = OsStr::new(name)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let mut hkey: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(root, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
                return None;
            }
            let mut val: u32 = 0;
            let mut size = std::mem::size_of::<u32>() as u32;
            let mut vtype: u32 = 0;
            let st = RegQueryValueExW(
                hkey,
                val_w.as_ptr(),
                std::ptr::null_mut(),
                &mut vtype,
                &mut val as *mut u32 as *mut u8,
                &mut size,
            );
            RegCloseKey(hkey);
            if st == 0 && vtype == REG_DWORD {
                Some(val)
            } else {
                None
            }
        };

        diag.global_timer_requests_enabled = read_dword(
            HKEY_LOCAL_MACHINE,
            r"SYSTEM\CurrentControlSet\Control\Session Manager\kernel",
            "GlobalTimerResolutionRequests",
        )
        .map(|v| v != 0);

        diag.windows_game_mode_enabled = read_dword(
            HKEY_CURRENT_USER,
            r"Software\Microsoft\GameBar",
            "AutoGameModeEnabled",
        )
        .map(|v| v != 0);
    }

    diag
}

/// Checks whether the host PC is currently on AC / wall power (`Some(true)`), DC battery (`Some(false)`),
/// or unknown (`None`).
pub fn is_on_ac_power() -> Option<bool> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

        #[repr(C)]
        struct SystemPowerStatus {
            ac_line_status: u8,
            battery_flag: u8,
            battery_life_percent: u8,
            system_status_flag: u8,
            battery_life_time: u32,
            battery_full_life_time: u32,
        }

        type GetSystemPowerStatusFn = unsafe extern "system" fn(*mut SystemPowerStatus) -> i32;
        let k32 = GetModuleHandleA(b"kernel32.dll\0".as_ptr());
        if !k32.is_null() {
            if let Some(addr) = GetProcAddress(k32, b"GetSystemPowerStatus\0".as_ptr()) {
                let get_pwr: GetSystemPowerStatusFn = std::mem::transmute(addr);
                let mut status: SystemPowerStatus = std::mem::zeroed();
                if get_pwr(&mut status) != 0 {
                    return match status.ac_line_status {
                        1 => Some(true),
                        0 => Some(false),
                        _ => None,
                    };
                }
            }
        }
    }
    None
}

#[cfg(windows)]
mod power_api {
    use super::WinGuid;
    use windows_sys::Win32::Foundation::FreeLibrary;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

    type PowerGetOverlaySchemeFn = unsafe extern "system" fn(*mut WinGuid) -> u32;
    type PowerSetActiveOverlaySchemeFn = unsafe extern "system" fn(*const WinGuid) -> u32;
    type PowerGetActiveSchemeFn =
        unsafe extern "system" fn(*mut core::ffi::c_void, *mut *mut WinGuid) -> u32;
    type PowerSetActiveSchemeFn =
        unsafe extern "system" fn(*mut core::ffi::c_void, *const WinGuid) -> u32;
    type LocalFreeFn = unsafe extern "system" fn(*mut core::ffi::c_void) -> *mut core::ffi::c_void;

    fn load_powrprof() -> windows_sys::Win32::Foundation::HMODULE {
        unsafe { crate::launcher::gpu_driver::load_system_dll("powrprof.dll") }
    }

    pub fn get_active_scheme() -> Option<WinGuid> {
        unsafe {
            let hmod = load_powrprof();
            if hmod.is_null() {
                return None;
            }
            let res = (|| {
                let get_p = GetProcAddress(hmod, b"PowerGetActiveScheme\0".as_ptr())?;
                let get_fn: PowerGetActiveSchemeFn = std::mem::transmute(get_p);
                let mut raw_ptr: *mut WinGuid = std::ptr::null_mut();
                if get_fn(std::ptr::null_mut(), &mut raw_ptr) != 0 || raw_ptr.is_null() {
                    return None;
                }
                let scheme = *raw_ptr;
                let k32 = GetModuleHandleA(b"kernel32.dll\0".as_ptr());
                if !k32.is_null() {
                    if let Some(lf) = GetProcAddress(k32, b"LocalFree\0".as_ptr()) {
                        let local_free: LocalFreeFn = std::mem::transmute(lf);
                        let _ = local_free(raw_ptr as *mut core::ffi::c_void);
                    }
                }
                Some(scheme)
            })();
            FreeLibrary(hmod);
            res
        }
    }

    /// Queries the current Balanced power overlay, preferring `PowerGetActualOverlayScheme`
    /// over `PowerGetEffectiveOverlayScheme` so the true user-selected overlay is captured.
    pub fn get_current_overlay() -> Option<WinGuid> {
        unsafe {
            let hmod = load_powrprof();
            if hmod.is_null() {
                return None;
            }
            let res = (|| {
                let get_p = GetProcAddress(hmod, b"PowerGetActualOverlayScheme\0".as_ptr())
                    .or_else(|| GetProcAddress(hmod, b"PowerGetEffectiveOverlayScheme\0".as_ptr()))?;
                let get_fn: PowerGetOverlaySchemeFn = std::mem::transmute(get_p);
                let mut prev = WinGuid {
                    data1: 0,
                    data2: 0,
                    data3: 0,
                    data4: [0; 8],
                };
                if get_fn(&mut prev) == 0 {
                    Some(prev)
                } else {
                    None
                }
            })();
            FreeLibrary(hmod);
            res
        }
    }

    pub fn restore_overlay(target: &WinGuid) -> bool {
        unsafe {
            let hmod = load_powrprof();
            if hmod.is_null() {
                return false;
            }
            let ok = if let Some(set_p) =
                GetProcAddress(hmod, b"PowerSetActiveOverlayScheme\0".as_ptr())
            {
                let set_fn: PowerSetActiveOverlaySchemeFn = std::mem::transmute(set_p);
                set_fn(target as *const WinGuid) == 0
            } else {
                false
            };
            FreeLibrary(hmod);
            ok
        }
    }

    pub fn restore_classic_scheme(target: &WinGuid) -> bool {
        unsafe {
            let hmod = load_powrprof();
            if hmod.is_null() {
                return false;
            }
            let ok = if let Some(set_p) = GetProcAddress(hmod, b"PowerSetActiveScheme\0".as_ptr()) {
                let set_fn: PowerSetActiveSchemeFn = std::mem::transmute(set_p);
                set_fn(std::ptr::null_mut(), target as *const WinGuid) == 0
            } else {
                false
            };
            FreeLibrary(hmod);
            ok
        }
    }
}

/// Restores saved Windows power mode under an already-held `ConfigFileLock`.
/// Defers AC overlay restoration while on DC battery so the user's battery overlay is never overwritten,
/// and only clears `power_mode_managed_by_oxidestrap` when Win32 restoration actually succeeds.
fn restore_saved_power_mode_under_lock(state: &mut crate::config::AppState) -> bool {
    if !state.power_mode_managed_by_oxidestrap {
        return false;
    }

    if should_defer_ac_overlay_restore(state.saved_power_overlay_guid.is_some(), is_on_ac_power()) {
        return false;
    }

    #[cfg(windows)]
    {
        let mut all_ok = true;
        if let Some(ref ov_str) = state.saved_power_overlay_guid {
            if let Some(guid) = parse_win_guid(ov_str) {
                if !power_api::restore_overlay(&guid) {
                    all_ok = false;
                }
            }
        }
        if let Some(ref sc_str) = state.saved_power_scheme_guid {
            if let Some(guid) = parse_win_guid(sc_str) {
                if !power_api::restore_classic_scheme(&guid) {
                    all_ok = false;
                }
            }
        }
        if !all_ok {
            return false;
        }
    }

    state.saved_power_overlay_guid = None;
    state.saved_power_scheme_guid = None;
    state.power_mode_managed_by_oxidestrap = false;
    let _ = state.save();
    true
}

/// Crash-safe RAII guard that temporarily enables Windows "Best Performance" power mode
/// (strictly on AC power) while any Roblox Player or Roblox Studio instance is running,
/// persisting the original GUID in `AppState` BEFORE mutating OS state and restoring it once idle.
pub struct SessionPowerGuard {
    active: bool,
}

impl SessionPowerGuard {
    fn try_engage_power_mode(enabled: bool, adopt_if_already_managed: bool) -> bool {
        if !enabled
            || crate::launcher::gpu_driver::is_test_harness_active()
            || crate::launcher::process::is_test_safety_guard_active()
        {
            return false;
        }

        let ac_ok = should_engage_best_performance_power(enabled, is_on_ac_power());
        if !ac_ok && !adopt_if_already_managed {
            return false;
        }

        #[cfg(windows)]
        {
            let _lock = crate::config::ConfigFileLock::acquire();
            let mut state = crate::config::AppState::load_raw();
            if state.power_mode_managed_by_oxidestrap {
                // Another active OxideStrap watcher or pre-launch handoff already saved the
                // original GUID & engaged Best Performance; adopt without overwriting original GUID.
                return true;
            }
            if !ac_ok {
                return false;
            }

            let Some(active_scheme) = power_api::get_active_scheme() else {
                return false;
            };

            match classify_active_power_scheme(&active_scheme) {
                PowerModeAction::UseBalancedOverlay => {
                    if let Some(prev_overlay) = power_api::get_current_overlay() {
                        if prev_overlay == GUID_OVERLAY_BEST_PERFORMANCE {
                            return false;
                        }
                        // Persist saved GUID BEFORE calling PowerSetActiveOverlayScheme (crash-safe)
                        state.saved_power_overlay_guid = Some(format_win_guid(&prev_overlay));
                        state.saved_power_scheme_guid = None;
                        state.power_mode_managed_by_oxidestrap = true;
                        let _ = state.save();

                        if power_api::restore_overlay(&GUID_OVERLAY_BEST_PERFORMANCE) {
                            return true;
                        }
                        // Rollback state.json if Win32 mutation failed
                        state.saved_power_overlay_guid = None;
                        state.power_mode_managed_by_oxidestrap = false;
                        let _ = state.save();
                    }
                }
                PowerModeAction::SwitchPowerSaverToHighPerf => {
                    // Persist saved Power Saver GUID BEFORE switching to High Performance
                    state.saved_power_overlay_guid = None;
                    state.saved_power_scheme_guid = Some(format_win_guid(&active_scheme));
                    state.power_mode_managed_by_oxidestrap = true;
                    let _ = state.save();

                    if power_api::restore_classic_scheme(&GUID_MIN_POWER_SAVINGS) {
                        return true;
                    }
                    // Rollback state.json if Win32 mutation failed
                    state.saved_power_scheme_guid = None;
                    state.power_mode_managed_by_oxidestrap = false;
                    let _ = state.save();
                }
                PowerModeAction::LeaveUntouched => {
                    // Leave custom power plans (e.g. Atlas Power Scheme), High Performance, and Ultimate Performance untouched.
                }
            }
        }

        false
    }

    /// Engages Windows "Best Performance" power mode (AC power only) and records ownership in
    /// `AppState` without reverting on return, so `--watch` adopts it via [`SessionPowerGuard::enter`]
    /// and restores the saved GUID when Roblox exits.
    #[allow(dead_code)]
    pub fn engage_power_mode_for_handoff(enabled: bool) -> bool {
        Self::try_engage_power_mode(enabled, false)
    }

    pub fn enter(enabled: bool) -> Self {
        Self {
            active: Self::try_engage_power_mode(enabled, true),
        }
    }

    #[allow(dead_code)]
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Immediately restores the saved Windows power mode if the user toggles the setting off mid-session.
    #[allow(dead_code)]
    pub fn release_now(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        if crate::launcher::gpu_driver::is_test_harness_active()
            || crate::launcher::process::is_test_safety_guard_active()
        {
            return;
        }
        let _lock = crate::config::ConfigFileLock::acquire();
        let mut state = crate::config::AppState::load_raw();
        let _ = restore_saved_power_mode_under_lock(&mut state);
    }
}

impl Drop for SessionPowerGuard {
    fn drop(&mut self) {
        if self.active {
            recover_stale_power_mode_if_idle();
        }
    }
}

/// Restores the user's saved pre-session Windows power mode if OxideStrap currently manages it
/// AND zero `RobloxPlayerBeta.exe` and zero `RobloxStudioBeta.exe` processes are running.
pub fn recover_stale_power_mode_if_idle() {
    if crate::launcher::gpu_driver::is_test_harness_active()
        || crate::launcher::process::is_test_safety_guard_active()
    {
        return;
    }
    crate::launcher::process::invalidate_process_cache();
    let (player_pids, studio_pids) =
        crate::launcher::process::find_player_and_studio_pids_single_snapshot();
    if !player_pids.is_empty() || !studio_pids.is_empty() {
        return;
    }

    let _lock = crate::config::ConfigFileLock::acquire();
    let mut state = crate::config::AppState::load_raw();
    let _ = restore_saved_power_mode_under_lock(&mut state);
}

/// Pure crash-recovery state transition helper used for deterministic testing of `AppState` power recovery.
#[allow(dead_code)]
pub fn clear_power_recovery_state_if_idle(
    state: &mut crate::config::AppState,
    any_roblox_or_studio_alive: bool,
) -> Option<(Option<WinGuid>, Option<WinGuid>)> {
    if any_roblox_or_studio_alive || !state.power_mode_managed_by_oxidestrap {
        return None;
    }
    let ov = state
        .saved_power_overlay_guid
        .as_deref()
        .and_then(parse_win_guid);
    let sc = state
        .saved_power_scheme_guid
        .as_deref()
        .and_then(parse_win_guid);
    state.saved_power_overlay_guid = None;
    state.saved_power_scheme_guid = None;
    state.power_mode_managed_by_oxidestrap = false;
    Some((ov, sc))
}

// ============================================================================
// v0.4.0 Deterministic Input-Lag Reduction: Session 1:1 Mouse Linearity,
// Read-Only OS Latency Pipeline Audit, and On-Demand Micro-Benchmarks
// ============================================================================

/// Pure crash-recovery state transition helper for session-scoped 1:1 mouse linearity (`SPI_SETMOUSE`).
/// Retains the saved prior `[threshold1, threshold2, accel]` triple while any Roblox/Studio instance
/// is still alive, and pops it for deterministic OS restoration once idle.
pub fn clear_mouse_accel_recovery_state_if_idle(
    state: &mut crate::config::AppState,
    any_roblox_or_studio_alive: bool,
) -> Option<[u32; 3]> {
    if any_roblox_or_studio_alive {
        return None;
    }
    state.previous_mouse_params.take()
}

#[cfg(windows)]
mod mouse_api {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPIF_SENDCHANGE, SPI_GETFILTERKEYS, SPI_GETMOUSE, SPI_SETMOUSE,
    };

    #[repr(C)]
    struct FilterKeys {
        cb_size: u32,
        dw_flags: u32,
        i_wait_msec: u32,
        i_delay_msec: u32,
        i_repeat_msec: u32,
        i_bounce_msec: u32,
    }

    pub fn get_mouse_params() -> Option<[u32; 3]> {
        let mut params = [0u32; 3];
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETMOUSE,
                0,
                params.as_mut_ptr() as *mut core::ffi::c_void,
                0,
            )
        };
        if ok != 0 {
            Some(params)
        } else {
            None
        }
    }

    pub fn set_mouse_params(params: &[u32; 3]) -> bool {
        let mut copy = *params;
        unsafe {
            SystemParametersInfoW(
                SPI_SETMOUSE,
                0,
                copy.as_mut_ptr() as *mut core::ffi::c_void,
                SPIF_SENDCHANGE,
            ) != 0
        }
    }

    pub fn is_filter_keys_enabled() -> Option<bool> {
        let mut fk = FilterKeys {
            cb_size: std::mem::size_of::<FilterKeys>() as u32,
            dw_flags: 0,
            i_wait_msec: 0,
            i_delay_msec: 0,
            i_repeat_msec: 0,
            i_bounce_msec: 0,
        };
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETFILTERKEYS,
                fk.cb_size,
                &mut fk as *mut FilterKeys as *mut core::ffi::c_void,
                0,
            )
        };
        if ok != 0 {
            // FKF_FILTERKEYSON = 0x00000001
            Some((fk.dw_flags & 1) != 0)
        } else {
            None
        }
    }
}

/// Crash-safe RAII guard that temporarily disables Windows "Enhance pointer precision"
/// (`SPI_SETMOUSE([0, 0, 0])`) while Roblox Player or Roblox Studio is active, persisting the exact
/// prior `[threshold1, threshold2, accel]` triple in `AppState` and restoring it on exit or startup recovery.
pub struct SessionMouseAccelGuard {
    active: bool,
}

impl SessionMouseAccelGuard {
    pub fn enter(enabled: bool) -> Self {
        if !enabled
            || crate::launcher::gpu_driver::is_test_harness_active()
            || crate::launcher::process::is_test_safety_guard_active()
        {
            return Self { active: false };
        }

        #[cfg(windows)]
        {
            let _lock = crate::config::ConfigFileLock::acquire();
            let mut state = crate::config::AppState::load_raw();
            if state.previous_mouse_params.is_some() {
                // Another active watcher already snapshotted and disabled pointer acceleration.
                return Self { active: true };
            }
            if let Some(orig) = mouse_api::get_mouse_params() {
                if orig[2] == 0 {
                    // Already 1:1 linear; avoid unnecessary OS broadcasts or state writes.
                    return Self { active: false };
                }
                // Persist exact original triple BEFORE mutating OS state (power-loss safe).
                state.previous_mouse_params = Some(orig);
                let _ = state.save();
                if mouse_api::set_mouse_params(&[0, 0, 0]) {
                    return Self { active: true };
                } else {
                    state.previous_mouse_params = None;
                    let _ = state.save();
                }
            }
        }

        Self { active: false }
    }

    #[allow(dead_code)]
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Immediately restores saved mouse parameters if the user toggles the setting off mid-session.
    pub fn release_now(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        if crate::launcher::gpu_driver::is_test_harness_active()
            || crate::launcher::process::is_test_safety_guard_active()
        {
            return;
        }
        let _lock = crate::config::ConfigFileLock::acquire();
        let mut state = crate::config::AppState::load_raw();
        if let Some(orig) = state.previous_mouse_params.take() {
            #[cfg(windows)]
            {
                let _ = mouse_api::set_mouse_params(&orig);
            }
            let _ = state.save();
        }
    }
}

impl Drop for SessionMouseAccelGuard {
    fn drop(&mut self) {
        if self.active {
            recover_stale_mouse_accel_if_idle();
        }
    }
}

/// Restores the saved pre-session Windows mouse acceleration triple once zero
/// `RobloxPlayerBeta.exe` and zero `RobloxStudioBeta.exe` processes remain running.
pub fn recover_stale_mouse_accel_if_idle() {
    if crate::launcher::gpu_driver::is_test_harness_active()
        || crate::launcher::process::is_test_safety_guard_active()
    {
        return;
    }
    crate::launcher::process::invalidate_process_cache();
    let (player_pids, studio_pids) =
        crate::launcher::process::find_player_and_studio_pids_single_snapshot();
    if !player_pids.is_empty() || !studio_pids.is_empty() {
        return;
    }

    let _lock = crate::config::ConfigFileLock::acquire();
    let mut state = crate::config::AppState::load_raw();
    if let Some(orig) = clear_mouse_accel_recovery_state_if_idle(&mut state, false) {
        #[cfg(windows)]
        {
            let _ = mouse_api::set_mouse_params(&orig);
        }
        let _ = state.save();
    }
}

/// Pure deterministic recovery gate for session-scoped Windows Game Mode (`AutoGameModeEnabled`).
/// Pops and returns the saved prior value (`Some(Some(val))` or `Some(None)` if value did not exist)
/// only once zero Roblox Player and Studio processes are running.
/// Treats `game_mode_managed_by_oxidestrap || previous_game_mode_enabled.is_some()` as managed for
/// seamless backward compatibility with pre-upgrade `state.json` snapshots.
pub fn clear_game_mode_recovery_state_if_idle(
    state: &mut crate::config::AppState,
    any_session_running: bool,
) -> Option<Option<u32>> {
    if any_session_running {
        return None;
    }
    let managed =
        state.game_mode_managed_by_oxidestrap || state.previous_game_mode_enabled.is_some();
    if !managed {
        return None;
    }
    state.game_mode_managed_by_oxidestrap = false;
    Some(state.previous_game_mode_enabled.take())
}

#[cfg(windows)]
mod game_mode_api {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_DWORD,
    };

    const GAMEBAR_SUBKEY: &str = r"Software\Microsoft\GameBar";
    const VALUE_NAME: &str = "AutoGameModeEnabled";

    fn wide_null(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    pub fn read_game_mode_dword() -> Option<u32> {
        unsafe {
            let sub_w = wide_null(GAMEBAR_SUBKEY);
            let val_w = wide_null(VALUE_NAME);
            let mut hkey: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(HKEY_CURRENT_USER, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
                return None;
            }
            let mut val: u32 = 0;
            let mut size = std::mem::size_of::<u32>() as u32;
            let mut vtype: u32 = 0;
            let rc = RegQueryValueExW(
                hkey,
                val_w.as_ptr(),
                std::ptr::null_mut(),
                &mut vtype,
                &mut val as *mut u32 as *mut u8,
                &mut size,
            );
            RegCloseKey(hkey);
            if rc == 0 && vtype == REG_DWORD {
                Some(val)
            } else {
                None
            }
        }
    }

    pub fn set_game_mode_dword(val: u32) -> bool {
        unsafe {
            let sub_w = wide_null(GAMEBAR_SUBKEY);
            let val_w = wide_null(VALUE_NAME);
            let mut hkey: HKEY = std::ptr::null_mut();
            let mut disp: u32 = 0;
            if RegCreateKeyExW(
                HKEY_CURRENT_USER,
                sub_w.as_ptr(),
                0,
                std::ptr::null_mut(),
                0,
                KEY_SET_VALUE,
                std::ptr::null(),
                &mut hkey,
                &mut disp,
            ) != 0
            {
                return false;
            }
            let rc = RegSetValueExW(
                hkey,
                val_w.as_ptr(),
                0,
                REG_DWORD,
                &val as *const u32 as *const u8,
                std::mem::size_of::<u32>() as u32,
            );
            RegCloseKey(hkey);
            rc == 0
        }
    }

    pub fn delete_game_mode_value() -> bool {
        unsafe {
            let sub_w = wide_null(GAMEBAR_SUBKEY);
            let val_w = wide_null(VALUE_NAME);
            let mut hkey: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(HKEY_CURRENT_USER, sub_w.as_ptr(), 0, KEY_SET_VALUE, &mut hkey) != 0 {
                return false;
            }
            let rc = RegDeleteValueW(hkey, val_w.as_ptr());
            RegCloseKey(hkey);
            rc == 0
        }
    }
}

/// Crash-safe RAII guard that ensures Windows Game Mode (`HKCU\Software\Microsoft\GameBar\AutoGameModeEnabled = 1`)
/// is active while Roblox Player or Roblox Studio runs, suppressing background Windows updates/preemptions for
/// tighter 1%/0.1% low frametimes, and restores the user's exact prior registry state on exit.
pub struct SessionGameModeGuard {
    active: bool,
}

impl SessionGameModeGuard {
    /// Engages Windows Game Mode (`AutoGameModeEnabled = 1`) and records the exact prior registry
    /// value in `AppState` without reverting on return, so `--watch` adopts ownership via
    /// [`SessionGameModeGuard::enter`] and restores it cleanly when Roblox exits.
    #[allow(dead_code)]
    pub fn engage_game_mode_for_handoff(enabled: bool) -> bool {
        if !enabled
            || crate::launcher::gpu_driver::is_test_harness_active()
            || crate::launcher::process::is_test_safety_guard_active()
        {
            return false;
        }

        #[cfg(windows)]
        {
            let _lock = crate::config::ConfigFileLock::acquire();
            let mut state = crate::config::AppState::load_raw();
            if state.game_mode_managed_by_oxidestrap || state.previous_game_mode_enabled.is_some() {
                // Already engaged by an active watcher or pre-launch handoff; adopt without overwriting.
                return true;
            }
            let orig = game_mode_api::read_game_mode_dword();
            if orig == Some(1) {
                return false;
            }
            // Persist ownership + prior value BEFORE mutating registry (crash-safe)
            state.game_mode_managed_by_oxidestrap = true;
            state.previous_game_mode_enabled = orig;
            let _ = state.save();
            if game_mode_api::set_game_mode_dword(1) {
                return true;
            } else {
                state.game_mode_managed_by_oxidestrap = false;
                state.previous_game_mode_enabled = None;
                let _ = state.save();
            }
        }

        false
    }

    pub fn enter(enabled: bool) -> Self {
        Self {
            active: Self::engage_game_mode_for_handoff(enabled),
        }
    }

    #[allow(dead_code)]
    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn release_now(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        if crate::launcher::gpu_driver::is_test_harness_active()
            || crate::launcher::process::is_test_safety_guard_active()
        {
            return;
        }
        let _lock = crate::config::ConfigFileLock::acquire();
        let mut state = crate::config::AppState::load_raw();
        if let Some(orig) = clear_game_mode_recovery_state_if_idle(&mut state, false) {
            #[cfg(windows)]
            {
                match orig {
                    Some(v) => {
                        let _ = game_mode_api::set_game_mode_dword(v);
                    }
                    None => {
                        let _ = game_mode_api::delete_game_mode_value();
                    }
                }
            }
            let _ = state.save();
        }
    }
}

impl Drop for SessionGameModeGuard {
    fn drop(&mut self) {
        if self.active {
            recover_stale_game_mode_if_idle();
        }
    }
}

/// Pure handoff state transition helper for pre-launch engagement of Windows Power Mode and
/// Game Mode: records original values only if not already managed, so subsequent `--watch`
/// adoption never overwrites the pre-session baseline.
#[allow(dead_code)]
pub(crate) fn record_prelaunch_handoff_state(
    state: &mut crate::config::AppState,
    prev_power_overlay: Option<&WinGuid>,
    prev_game_mode: Option<Option<u32>>,
) -> (bool, bool) {
    let power_adopted_or_set = if state.power_mode_managed_by_oxidestrap {
        true
    } else if let Some(ov) = prev_power_overlay {
        state.saved_power_overlay_guid = Some(format_win_guid(ov));
        state.saved_power_scheme_guid = None;
        state.power_mode_managed_by_oxidestrap = true;
        true
    } else {
        false
    };

    let game_mode_adopted_or_set = if state.game_mode_managed_by_oxidestrap
        || state.previous_game_mode_enabled.is_some()
    {
        true
    } else if let Some(orig) = prev_game_mode {
        if orig == Some(1) {
            false
        } else {
            state.game_mode_managed_by_oxidestrap = true;
            state.previous_game_mode_enabled = orig;
            true
        }
    } else {
        false
    };

    (power_adopted_or_set, game_mode_adopted_or_set)
}

/// Engages Windows "Best Performance" power mode (strictly on AC power) and Windows Game Mode
/// before spawning Roblox, persisting original values in `AppState` for crash-safe `--watch`
/// adoption and automatic restoration once Roblox exits.
#[allow(dead_code)]
pub fn engage_prelaunch_power_and_game_mode(config: &crate::config::AppConfig) {
    let _ = SessionPowerGuard::engage_power_mode_for_handoff(config.auto_best_performance_power);
    let _ = SessionGameModeGuard::engage_game_mode_for_handoff(config.auto_windows_game_mode);
}

/// Restores the saved pre-session Windows Game Mode registry setting once zero
/// `RobloxPlayerBeta.exe` and zero `RobloxStudioBeta.exe` processes remain running.
pub fn recover_stale_game_mode_if_idle() {
    if crate::launcher::gpu_driver::is_test_harness_active()
        || crate::launcher::process::is_test_safety_guard_active()
    {
        return;
    }
    crate::launcher::process::invalidate_process_cache();
    let (player_pids, studio_pids) =
        crate::launcher::process::find_player_and_studio_pids_single_snapshot();
    if !player_pids.is_empty() || !studio_pids.is_empty() {
        return;
    }

    let _lock = crate::config::ConfigFileLock::acquire();
    let mut state = crate::config::AppState::load_raw();
    if let Some(orig) = clear_game_mode_recovery_state_if_idle(&mut state, false) {
        #[cfg(windows)]
        {
            match orig {
                Some(v) => {
                    let _ = game_mode_api::set_game_mode_dword(v);
                }
                None => {
                    let _ = game_mode_api::delete_game_mode_value();
                }
            }
        }
        let _ = state.save();
    }
}

/// Strictly read-only OS click-to-photon latency pipeline audit (zero UAC, zero HKLM writes).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InputLatencyAuditReport {
    /// `Some(true)` if Windows "Enhance pointer precision" is currently active.
    pub pointer_precision_enabled: Option<bool>,
    /// `Some(true)` if Windows FilterKeys is enabled (adds 300-1000ms keyboard delay).
    pub filter_keys_enabled: Option<bool>,
    /// `true` if `HKLM\SOFTWARE\Microsoft\Windows\Dwm\OverlayTestMode == 5` (MPO disabled, can break Independent Flip).
    pub mpo_disabled_in_registry: bool,
    /// `Some(true)` if Hardware-Accelerated GPU Scheduling (`HwSchMode == 2`) is enabled.
    pub hags_enabled: Option<bool>,
    /// `Some(true)` if Memory Integrity / HVCI (`HypervisorEnforcedCodeIntegrity\Enabled == 1`) is active.
    pub vbs_hvci_enabled: Option<bool>,
    /// `Some(true)` if Windows GameDVR background capture is enabled in HKCU
    /// (`AppCaptureEnabled == 1` or `GameDVR_Enabled == 1`), `Some(false)` if explicitly `0`, else `None`.
    pub game_dvr_capture_enabled: Option<bool>,
    /// Any `HKCU\...\AppCompatFlags\Layers` `RobloxPlayerBeta.exe` entries carrying `DISABLEDXMAXIMIZEDWINDOWEDMODE`.
    pub conflicting_fso_layers: Vec<String>,
}

/// Pure classifier for read-only HKCU GameDVR DWORDs (`AppCaptureEnabled`, `GameDVR_Enabled`).
pub(crate) fn classify_game_dvr_capture_dwords(
    app_capture_enabled: Option<u32>,
    game_dvr_enabled: Option<u32>,
) -> Option<bool> {
    if app_capture_enabled == Some(1) || game_dvr_enabled == Some(1) {
        Some(true)
    } else if app_capture_enabled == Some(0) || game_dvr_enabled == Some(0) {
        Some(false)
    } else {
        None
    }
}

/// Probes read-only Windows OS/registry input & presentation settings (safe, zero mutations).
pub fn probe_input_latency_audit() -> InputLatencyAuditReport {
    let mut report = InputLatencyAuditReport::default();

    #[cfg(windows)]
    unsafe {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::System::Registry::{
            RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
            HKEY_LOCAL_MACHINE, KEY_READ, REG_DWORD,
        };

        report.pointer_precision_enabled = mouse_api::get_mouse_params().map(|p| p[2] != 0);
        report.filter_keys_enabled = mouse_api::is_filter_keys_enabled();
        report.conflicting_fso_layers =
            crate::launcher::gpu_driver::detect_conflicting_fso_compat_layers();

        let read_reg_dword = |root: HKEY, subkey: &str, name: &str| -> Option<u32> {
            let sub_w: Vec<u16> = OsStr::new(subkey)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let val_w: Vec<u16> = OsStr::new(name)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let mut hkey: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(root, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
                return None;
            }
            let mut val: u32 = 0;
            let mut size = std::mem::size_of::<u32>() as u32;
            let mut vtype: u32 = 0;
            let st = RegQueryValueExW(
                hkey,
                val_w.as_ptr(),
                std::ptr::null_mut(),
                &mut vtype,
                &mut val as *mut u32 as *mut u8,
                &mut size,
            );
            RegCloseKey(hkey);
            if st == 0 && vtype == REG_DWORD {
                Some(val)
            } else {
                None
            }
        };

        report.mpo_disabled_in_registry =
            read_reg_dword(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\Dwm", "OverlayTestMode")
                == Some(5);
        report.hags_enabled = read_reg_dword(
            HKEY_LOCAL_MACHINE,
            r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers",
            "HwSchMode",
        )
        .map(|v| v == 2);
        report.vbs_hvci_enabled = read_reg_dword(
            HKEY_LOCAL_MACHINE,
            r"SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity",
            "Enabled",
        )
        .map(|v| v == 1);

        let app_capture = read_reg_dword(
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\GameDVR",
            "AppCaptureEnabled",
        );
        let game_dvr = read_reg_dword(
            HKEY_CURRENT_USER,
            r"System\GameConfigStore",
            "GameDVR_Enabled",
        );
        report.game_dvr_capture_enabled =
            classify_game_dvr_capture_dwords(app_capture, game_dvr);
    }

    report
}

/// Pure deterministic classifier turning read-only OS probes into plain-English latency advisories.
pub fn summarize_latency_bottlenecks(
    audit: &InputLatencyAuditReport,
    timer: &TimerDiagnostics,
    config: &crate::config::AppConfig,
) -> Vec<String> {
    let mut issues = Vec::new();
    if audit.filter_keys_enabled == Some(true) {
        issues.push(
            "Windows FilterKeys is ON (adds 300-1000ms keyboard delay) -> turn off in Accessibility > Keyboard."
                .to_string(),
        );
    }
    if !audit.conflicting_fso_layers.is_empty() {
        issues.push(format!(
            "{} RobloxPlayerBeta.exe compat entry has DISABLEDXMAXIMIZEDWINDOWEDMODE (blocks Win11 Independent Flip).",
            audit.conflicting_fso_layers.len()
        ));
    }
    if audit.mpo_disabled_in_registry {
        issues.push(
            "DWM OverlayTestMode=5 (MPO disabled) detected in HKLM -> can force DWM composition latency (+1 frame)."
                .to_string(),
        );
    }
    if audit.pointer_precision_enabled == Some(true) && !config.disable_mouse_accel_while_playing {
        issues.push(
            "Windows Enhance Pointer Precision is ON -> enable Session 1:1 Pointer Linearity for raw mouse response."
                .to_string(),
        );
    }
    if config.effective_gpu_low_latency_mode() != crate::config::GpuLowLatencyMode::Ultra {
        issues.push(format!(
            "GPU Driver Low-Latency is {} -> switch to Ultra for minimum render queue depth.",
            config.effective_gpu_low_latency_mode().label()
        ));
    }
    if timer.supported && timer.current_ms > 2.0 {
        issues.push(format!(
            "Current OS timer tick is {:.2}ms (idle) -> Sub-ms Timer + GlobalTimerResolutionRequests=1 trims wakeup jitter.",
            timer.current_ms
        ));
    }
    if audit.vbs_hvci_enabled == Some(true) {
        issues.push(
            "Windows Memory Integrity (HVCI/VBS) is ON (advisory: can add 2-8% CPU frame-time overhead)."
                .to_string(),
        );
    }
    if audit.game_dvr_capture_enabled == Some(true) {
        issues.push(
            "Windows GameDVR background capture is ON -> turn off in Settings > Gaming > Captures to avoid DWM capture overhead."
                .to_string(),
        );
    }
    issues
}

/// Pure deterministic percentile helper (`pct` in `0.0..=100.0`) over an already-sorted non-empty slice.
pub fn compute_percentile_f64(sorted: &[f64], pct: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let clamped = pct.clamp(0.0, 100.0);
    let idx = ((clamped / 100.0) * (sorted.len().saturating_sub(1) as f64)).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TimerJitterResult {
    pub samples: usize,
    pub p50_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
}

/// On-demand Dashboard micro-benchmark measuring actual `sleep(1ms)` OS wakeup duration (`p50`/`p99`/`max`).
/// Runs ONLY when the user clicks the verifier button - 0% CPU during normal usage or gameplay.
pub fn measure_timer_wakeup_jitter_ms(samples: usize) -> TimerJitterResult {
    let n = samples.clamp(1, 200);
    let mut durations = Vec::with_capacity(n);
    for _ in 0..n {
        let t0 = std::time::Instant::now();
        std::thread::sleep(std::time::Duration::from_millis(1));
        durations.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    durations.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    TimerJitterResult {
        samples: durations.len(),
        p50_ms: compute_percentile_f64(&durations, 50.0),
        p99_ms: compute_percentile_f64(&durations, 99.0),
        max_ms: durations.last().copied().unwrap_or(0.0),
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MousePollResult {
    pub samples: usize,
    pub estimated_hz: u32,
    pub avg_interval_ms: f64,
    pub p99_interval_ms: f64,
}

/// Pure metric aggregator for raw mouse inter-packet intervals (in milliseconds).
/// Ignores sub-0.05ms duplicate bursts and >50ms hand pauses so the reported Hz reflects true hardware polling.
pub fn compute_mouse_poll_metrics(intervals_ms: &[f64]) -> MousePollResult {
    let mut active: Vec<f64> = intervals_ms
        .iter()
        .copied()
        .filter(|dt| dt.is_finite() && *dt >= 0.05 && *dt <= 50.0)
        .collect();
    if active.is_empty() {
        return MousePollResult::default();
    }
    active.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let sum: f64 = active.iter().sum();
    let avg = sum / (active.len() as f64);
    let p50 = compute_percentile_f64(&active, 50.0);
    let p99 = compute_percentile_f64(&active, 99.0);
    let est_hz = if p50 > 0.0 {
        (1000.0 / p50).round().clamp(1.0, 16_000.0) as u32
    } else {
        0
    };
    MousePollResult {
        samples: active.len(),
        estimated_hz: est_hz,
        avg_interval_ms: avg,
        p99_interval_ms: p99,
    }
}

#[cfg(windows)]
static RAW_MOUSE_BENCH_CLASS_SEQ: AtomicU64 = AtomicU64::new(1);

/// On-demand Dashboard benchmark measuring live mouse HID polling rate (`Hz`) via a short-lived
/// message-only Win32 Raw Input window (`RIDEV_INPUTSINK` + `WM_INPUT`), strictly bounded to `duration_ms`.
/// Snapshots and restores any existing mouse `RAWINPUTDEVICE` registration (preserving `winit`/`eframe`)
/// and cleanly destroys the temporary window before returning. Never runs automatically during gameplay.
pub fn measure_mouse_polling_rate_hz(duration_ms: u64) -> MousePollResult {
    if crate::launcher::gpu_driver::is_test_harness_active()
        || crate::launcher::process::is_test_safety_guard_active()
    {
        return MousePollResult::default();
    }

    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use std::time::{Duration, Instant};
        use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetModuleHandleW, GetProcAddress};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
            KillTimer, RegisterClassExW, SetTimer, UnregisterClassW, HWND_MESSAGE, MSG,
            WM_INPUT, WM_TIMER, WNDCLASSEXW,
        };

        #[repr(C)]
        #[derive(Clone, Copy)]
        #[allow(dead_code)]
        struct RawInputDevice {
            us_usage_page: u16,
            us_usage: u16,
            dw_flags: u32,
            hwnd_target: HWND,
        }

        type RegisterRawInputDevicesFn =
            unsafe extern "system" fn(*const RawInputDevice, u32, u32) -> i32;
        type GetRegisteredRawInputDevicesFn =
            unsafe extern "system" fn(*mut RawInputDevice, *mut u32, u32) -> u32;

        const HID_USAGE_PAGE_GENERIC: u16 = 0x01;
        const HID_USAGE_GENERIC_MOUSE: u16 = 0x02;
        const RIDEV_REMOVE: u32 = 0x00000001;
        const RIDEV_INPUTSINK: u32 = 0x00000100;
        const TIMER_ID: usize = 1;

        unsafe extern "system" fn raw_poll_wnd_proc(
            hwnd: HWND,
            msg: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> LRESULT {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }

        let bounded_ms = duration_ms.clamp(250, 5000);
        unsafe {
            let user32 = GetModuleHandleA(b"user32.dll\0".as_ptr());
            if user32.is_null() {
                return MousePollResult::default();
            }
            let Some(reg_ptr) = GetProcAddress(user32, b"RegisterRawInputDevices\0".as_ptr()) else {
                return MousePollResult::default();
            };
            let register_raw_input: RegisterRawInputDevicesFn = std::mem::transmute(reg_ptr);
            let get_raw_input: Option<GetRegisteredRawInputDevicesFn> =
                GetProcAddress(user32, b"GetRegisteredRawInputDevices\0".as_ptr())
                    .map(|p| std::mem::transmute(p));

            // Snapshot any prior mouse Raw Input device (e.g. winit/eframe) BEFORE overwriting registration
            let mut prior_mouse_device: Option<RawInputDevice> = None;
            if let Some(get_devs) = get_raw_input {
                let mut count: u32 = 0;
                let rid_size = std::mem::size_of::<RawInputDevice>() as u32;
                let _ = get_devs(std::ptr::null_mut(), &mut count, rid_size);
                if count > 0 && count <= 64 {
                    let mut existing = vec![
                        RawInputDevice {
                            us_usage_page: 0,
                            us_usage: 0,
                            dw_flags: 0,
                            hwnd_target: std::ptr::null_mut(),
                        };
                        count as usize
                    ];
                    let rc = get_devs(existing.as_mut_ptr(), &mut count, rid_size);
                    if rc != u32::MAX {
                        let valid_len = (rc as usize).min(existing.len());
                        prior_mouse_device = existing[..valid_len].iter().copied().find(|d| {
                            d.us_usage_page == HID_USAGE_PAGE_GENERIC
                                && d.us_usage == HID_USAGE_GENERIC_MOUSE
                        });
                    }
                }
            }

            let h_inst = GetModuleHandleW(std::ptr::null());
            let seq = RAW_MOUSE_BENCH_CLASS_SEQ.fetch_add(1, Ordering::Relaxed);
            let class_name_str = format!("OxideStrapRawMouseBench_{}_{}", std::process::id(), seq);
            let class_name: Vec<u16> = OsStr::new(&class_name_str)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();

            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(raw_poll_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: h_inst,
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: class_name.as_ptr(),
                hIconSm: std::ptr::null_mut(),
            };
            if RegisterClassExW(&wc) == 0 {
                return MousePollResult::default();
            }

            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                std::ptr::null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                std::ptr::null_mut(),
                h_inst,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                let _ = UnregisterClassW(class_name.as_ptr(), h_inst);
                return MousePollResult::default();
            }

            let rid_add = RawInputDevice {
                us_usage_page: HID_USAGE_PAGE_GENERIC,
                us_usage: HID_USAGE_GENERIC_MOUSE,
                dw_flags: RIDEV_INPUTSINK,
                hwnd_target: hwnd,
            };
            let registered = register_raw_input(
                &rid_add,
                1,
                std::mem::size_of::<RawInputDevice>() as u32,
            ) != 0;

            let mut intervals_ms: Vec<f64> = Vec::with_capacity(4096);
            if registered {
                // Only enter blocking GetMessageW loop when SetTimer actually succeeded
                let timer_set = SetTimer(hwnd, TIMER_ID, bounded_ms as u32, None) != 0;
                if timer_set {
                    let deadline = Instant::now() + Duration::from_millis(bounded_ms + 150);
                    let mut last_packet: Option<Instant> = None;
                    let mut msg: MSG = std::mem::zeroed();

                    while Instant::now() < deadline {
                        let rc = GetMessageW(&mut msg, hwnd, 0, 0);
                        if rc <= 0 {
                            break;
                        }
                        if msg.message == WM_TIMER {
                            break;
                        }
                        if msg.message == WM_INPUT {
                            let now = Instant::now();
                            if let Some(prev) = last_packet {
                                intervals_ms.push(now.duration_since(prev).as_secs_f64() * 1000.0);
                            }
                            last_packet = Some(now);
                        }
                        DispatchMessageW(&msg);
                    }

                    let _ = KillTimer(hwnd, TIMER_ID);
                }

                // Restore prior process-wide mouse Raw Input target (e.g. winit/eframe) if one existed,
                // otherwise unregister cleanly with RIDEV_REMOVE + NULL hwndTarget.
                if let Some(prev_rid) = prior_mouse_device {
                    let _ = register_raw_input(
                        &prev_rid,
                        1,
                        std::mem::size_of::<RawInputDevice>() as u32,
                    );
                } else {
                    let rid_rem = RawInputDevice {
                        us_usage_page: HID_USAGE_PAGE_GENERIC,
                        us_usage: HID_USAGE_GENERIC_MOUSE,
                        dw_flags: RIDEV_REMOVE,
                        hwnd_target: std::ptr::null_mut(),
                    };
                    let _ = register_raw_input(
                        &rid_rem,
                        1,
                        std::mem::size_of::<RawInputDevice>() as u32,
                    );
                }
            }

            let _ = DestroyWindow(hwnd);
            let _ = UnregisterClassW(class_name.as_ptr(), h_inst);
            compute_mouse_poll_metrics(&intervals_ms)
        }
    }

    #[cfg(not(windows))]
    {
        let _ = duration_ms;
        MousePollResult::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_classify_cpu_sets_hybrid_intel_pins_only_p_cores() {
        // Simulate 14700K / 14900K style: 16 P-core logical threads (eff=1) + 16 E-cores (eff=0)
        let mut entries = Vec::new();
        for i in 0..16u8 {
            entries.push(CpuSetEntry {
                id: 256 + i as u32,
                group: 0,
                logical_index: i,
                core_index: i / 2,
                last_level_cache_index: 0,
                efficiency_class: 1,
            });
        }
        for i in 16..32u8 {
            entries.push(CpuSetEntry {
                id: 256 + i as u32,
                group: 0,
                logical_index: i,
                core_index: i,
                last_level_cache_index: 0,
                efficiency_class: 0,
            });
        }

        let strat = classify_cpu_sets(&entries, &[((0, 0), 36 * 1024 * 1024)]);
        match strat {
            CpuPinStrategy::PinToPerformanceCores {
                p_core_ids,
                p_logical_count,
                e_logical_count,
            } => {
                assert_eq!(p_logical_count, 16);
                assert_eq!(e_logical_count, 16);
                assert_eq!(p_core_ids.len(), 16);
                assert_eq!(p_core_ids[0], 256);
                assert_eq!(p_core_ids[15], 271);
            }
            other => panic!("Expected PinToPerformanceCores, got {:?}", other),
        }
    }

    #[test]
    fn test_classify_cpu_sets_asymmetric_x3d_pins_vcache_ccd() {
        // Simulate Ryzen 9 7950X3D / 9950X3D: 16 threads on CCD0 (96MB L3) + 16 threads on CCD1 (32MB L3)
        let mut entries = Vec::new();
        for i in 0..16u8 {
            entries.push(CpuSetEntry {
                id: 256 + i as u32,
                group: 0,
                logical_index: i,
                core_index: i / 2,
                last_level_cache_index: 0,
                efficiency_class: 0,
            });
        }
        for i in 16..32u8 {
            entries.push(CpuSetEntry {
                id: 256 + i as u32,
                group: 0,
                logical_index: i,
                core_index: i / 2,
                last_level_cache_index: 16,
                efficiency_class: 0,
            });
        }

        let strat = classify_cpu_sets(
            &entries,
            &[
                ((0, 0), 96 * 1024 * 1024),
                ((0, 16), 32 * 1024 * 1024),
            ],
        );
        match strat {
            CpuPinStrategy::PinToVcacheCcd {
                vcache_ids,
                vcache_l3_mb,
                other_l3_mb,
            } => {
                assert_eq!(vcache_l3_mb, 96);
                assert_eq!(other_l3_mb, 32);
                assert_eq!(vcache_ids.len(), 16);
                assert_eq!(vcache_ids[0], 256);
                assert_eq!(vcache_ids[15], 271);
            }
            other => panic!("Expected PinToVcacheCcd, got {:?}", other),
        }
    }

    #[test]
    fn test_classify_cpu_sets_homogeneous_and_symmetric_dual_ccd_are_noop() {
        // Single-CCD 6C/12T Ryzen 5 9600X
        let entries: Vec<CpuSetEntry> = (0..12u8)
            .map(|i| CpuSetEntry {
                id: 256 + i as u32,
                group: 0,
                logical_index: i,
                core_index: i / 2,
                last_level_cache_index: 0,
                efficiency_class: 0,
            })
            .collect();
        let strat = classify_cpu_sets(&entries, &[((0, 0), 32 * 1024 * 1024)]);
        assert_eq!(strat, CpuPinStrategy::UniformNoPin { logical_count: 12 });
        assert!(strat.target_cpu_set_ids().is_none());

        // Symmetric dual-CCD (both 32MB L3) must NOT restrict multi-threaded Studio builds
        let mut sym = Vec::new();
        for i in 0..16u8 {
            sym.push(CpuSetEntry {
                id: 256 + i as u32,
                group: 0,
                logical_index: i,
                core_index: i / 2,
                last_level_cache_index: if i < 8 { 0 } else { 8 },
                efficiency_class: 0,
            });
        }
        let sym_strat = classify_cpu_sets(
            &sym,
            &[
                ((0, 0), 32 * 1024 * 1024),
                ((0, 8), 32 * 1024 * 1024),
            ],
        );
        assert_eq!(sym_strat, CpuPinStrategy::UniformNoPin { logical_count: 16 });
    }

    #[test]
    fn test_timer_resolution_target_clamping() {
        assert_eq!(compute_target_timer_resolution_100ns(5_000, 156_250), 5_000);
        assert_eq!(compute_target_timer_resolution_100ns(5_006, 156_250), 5_006);
        assert_eq!(compute_target_timer_resolution_100ns(10_000, 156_250), 10_000);
        assert_eq!(compute_target_timer_resolution_100ns(1_000, 156_250), 5_000);
    }

    #[test]
    fn test_power_guard_policy_guid_roundtrip_and_crash_recovery() {
        assert!(should_engage_best_performance_power(true, Some(true)));
        assert!(should_engage_best_performance_power(true, None));
        assert!(!should_engage_best_performance_power(true, Some(false)));
        assert!(!should_engage_best_performance_power(false, Some(true)));

        let ov_s = format_win_guid(&GUID_OVERLAY_BEST_PERFORMANCE);
        assert_eq!(ov_s, "DED574B5-45A0-4F42-8737-46345C09C238");
        assert_eq!(parse_win_guid(&ov_s), Some(GUID_OVERLAY_BEST_PERFORMANCE));

        let sc_s = format_win_guid(&GUID_MIN_POWER_SAVINGS);
        assert_eq!(sc_s, "8C5E7FDA-E8BF-4A96-9A85-A6E23A8C635C");
        assert_eq!(parse_win_guid(&sc_s), Some(GUID_MIN_POWER_SAVINGS));

        let mut st = crate::config::AppState::default();
        st.power_mode_managed_by_oxidestrap = true;
        st.saved_power_overlay_guid = Some(ov_s.clone());
        // Must NOT clear while any Roblox/Studio instance is still running
        assert!(clear_power_recovery_state_if_idle(&mut st, true).is_none());
        assert!(st.power_mode_managed_by_oxidestrap);

        // Once both Player & Studio are idle, clears and returns original GUID for restoration
        let restored = clear_power_recovery_state_if_idle(&mut st, false).unwrap();
        assert_eq!(restored.0, Some(GUID_OVERLAY_BEST_PERFORMANCE));
        assert!(!st.power_mode_managed_by_oxidestrap);
        assert!(st.saved_power_overlay_guid.is_none());
    }

    #[test]
    fn test_v040_mouse_accel_crash_recovery_and_harness_safety() {
        let mut st = crate::config::AppState::default();
        st.previous_mouse_params = Some([6, 10, 1]);

        // Must NOT clear while any Roblox Player or Studio instance is still alive
        assert!(clear_mouse_accel_recovery_state_if_idle(&mut st, true).is_none());
        assert_eq!(st.previous_mouse_params, Some([6, 10, 1]));

        // Once both Player & Studio are idle, pops exact saved triple for OS restoration
        assert_eq!(
            clear_mouse_accel_recovery_state_if_idle(&mut st, false),
            Some([6, 10, 1])
        );
        assert!(st.previous_mouse_params.is_none());

        // Under test harness, SessionMouseAccelGuard::enter must NEVER mutate host mouse state
        let guard = SessionMouseAccelGuard::enter(true);
        assert!(!guard.is_active());
    }

    #[test]
    fn test_session_game_mode_crash_recovery_and_harness_safety() {
        let mut st = crate::config::AppState::default();
        st.game_mode_managed_by_oxidestrap = true;
        st.previous_game_mode_enabled = Some(0);

        // Must NOT clear while any Roblox Player or Studio instance is still alive
        assert!(clear_game_mode_recovery_state_if_idle(&mut st, true).is_none());
        assert!(st.game_mode_managed_by_oxidestrap);
        assert_eq!(st.previous_game_mode_enabled, Some(0));

        // Once both Player & Studio are idle, pops exact prior DWORD for restoration
        assert_eq!(
            clear_game_mode_recovery_state_if_idle(&mut st, false),
            Some(Some(0))
        );
        assert!(!st.game_mode_managed_by_oxidestrap);
        assert!(st.previous_game_mode_enabled.is_none());

        // Absent-key snapshot (`managed = true`, `previous = None`) MUST survive serde_json round-trip
        // (regression test for Option<Option<u32>> JSON null-collapse bug)
        st.game_mode_managed_by_oxidestrap = true;
        st.previous_game_mode_enabled = None;
        let encoded = serde_json::to_string(&st).expect("AppState serialize");
        let mut decoded: crate::config::AppState =
            serde_json::from_str(&encoded).expect("AppState deserialize");
        assert!(decoded.game_mode_managed_by_oxidestrap);
        assert!(decoded.previous_game_mode_enabled.is_none());
        assert_eq!(
            clear_game_mode_recovery_state_if_idle(&mut decoded, false),
            Some(None)
        );
        assert!(!decoded.game_mode_managed_by_oxidestrap);
        assert!(decoded.previous_game_mode_enabled.is_none());

        // Backward compatibility with legacy pre-upgrade state.json having only `previous_game_mode_enabled: 0`
        let mut legacy: crate::config::AppState =
            serde_json::from_str(r#"{"previous_game_mode_enabled": 0}"#)
                .expect("legacy AppState deserialize");
        assert!(!legacy.game_mode_managed_by_oxidestrap);
        assert_eq!(legacy.previous_game_mode_enabled, Some(0));
        assert_eq!(
            clear_game_mode_recovery_state_if_idle(&mut legacy, false),
            Some(Some(0))
        );
        assert!(!legacy.game_mode_managed_by_oxidestrap);
        assert!(legacy.previous_game_mode_enabled.is_none());

        // Under test harness, SessionGameModeGuard::enter must NEVER mutate host registry
        let guard = SessionGameModeGuard::enter(true);
        assert!(!guard.is_active());
    }

    #[test]
    fn test_v040_latency_audit_classifier_and_benchmark_math() {
        let mut audit = InputLatencyAuditReport {
            pointer_precision_enabled: Some(true),
            filter_keys_enabled: Some(true),
            mpo_disabled_in_registry: true,
            hags_enabled: Some(true),
            vbs_hvci_enabled: Some(true),
            game_dvr_capture_enabled: None,
            conflicting_fso_layers: vec![r"C:\Roblox\RobloxPlayerBeta.exe".to_string()],
        };
        let timer = TimerDiagnostics {
            supported: true,
            current_ms: 15.625,
            min_ms: 0.5,
            max_ms: 15.625,
            global_timer_requests_enabled: Some(false),
            windows_game_mode_enabled: Some(true),
        };
        let mut cfg = crate::config::AppConfig::default();
        cfg.set_gpu_low_latency_mode(crate::config::GpuLowLatencyMode::On);
        cfg.disable_mouse_accel_while_playing = false;

        let issues = summarize_latency_bottlenecks(&audit, &timer, &cfg);
        assert_eq!(issues.len(), 7);
        assert!(issues.iter().any(|s| s.contains("FilterKeys")));
        assert!(issues.iter().any(|s| s.contains("DISABLEDXMAXIMIZEDWINDOWEDMODE")));
        assert!(issues.iter().any(|s| s.contains("OverlayTestMode=5")));
        assert!(issues.iter().any(|s| s.contains("Enhance Pointer Precision")));
        assert!(issues.iter().any(|s| s.contains("Ultra")));

        // Clean state reports zero bottlenecks
        audit = InputLatencyAuditReport {
            pointer_precision_enabled: Some(false),
            filter_keys_enabled: Some(false),
            mpo_disabled_in_registry: false,
            hags_enabled: Some(true),
            vbs_hvci_enabled: Some(false),
            game_dvr_capture_enabled: Some(false),
            conflicting_fso_layers: Vec::new(),
        };
        let fast_timer = TimerDiagnostics {
            supported: true,
            current_ms: 0.5,
            min_ms: 0.5,
            max_ms: 15.625,
            global_timer_requests_enabled: Some(true),
            windows_game_mode_enabled: Some(true),
        };
        cfg.set_gpu_low_latency_mode(crate::config::GpuLowLatencyMode::Ultra);
        assert!(summarize_latency_bottlenecks(&audit, &fast_timer, &cfg).is_empty());

        // Percentile & mouse polling rate math (ignores idle pauses > 50ms and bursts < 0.05ms)
        assert_eq!(compute_percentile_f64(&[1.0, 2.0, 3.0, 4.0, 5.0], 50.0), 3.0);
        assert_eq!(compute_percentile_f64(&[1.0, 2.0, 3.0, 4.0, 5.0], 99.0), 5.0);

        let poll = compute_mouse_poll_metrics(&[0.01, 1.0, 1.0, 1.0, 1.0, 250.0, 1.0, 2.0]);
        assert_eq!(poll.samples, 6);
        assert_eq!(poll.estimated_hz, 1000);
        assert!((poll.p99_interval_ms - 2.0).abs() < 0.01);

        let jitter = measure_timer_wakeup_jitter_ms(3);
        assert_eq!(jitter.samples, 3);
        assert!(jitter.p50_ms > 0.0 && jitter.max_ms >= jitter.p50_ms);
    }

    #[test]
    fn test_watcher_timer_throttling_mask_and_game_dvr_audit_defaults() {
        // Watcher opt-out MUST set ONLY IGNORE_TIMER_RESOLUTION (0x4) and never EXECUTION_SPEED (0x1)
        assert_eq!(WATCHER_TIMER_THROTTLING_CONTROL_MASK, 0x4);
        assert_eq!(WATCHER_TIMER_THROTTLING_CONTROL_MASK & 0x1, 0);

        // InputLatencyAuditReport defaults game_dvr_capture_enabled to None
        let def = InputLatencyAuditReport::default();
        assert_eq!(def.game_dvr_capture_enabled, None);

        // Read-only GameDVR DWORD classification matrix
        assert_eq!(classify_game_dvr_capture_dwords(Some(1), Some(0)), Some(true));
        assert_eq!(classify_game_dvr_capture_dwords(Some(0), Some(1)), Some(true));
        assert_eq!(classify_game_dvr_capture_dwords(Some(1), None), Some(true));
        assert_eq!(classify_game_dvr_capture_dwords(None, Some(1)), Some(true));
        assert_eq!(classify_game_dvr_capture_dwords(Some(0), Some(0)), Some(false));
        assert_eq!(classify_game_dvr_capture_dwords(Some(0), None), Some(false));
        assert_eq!(classify_game_dvr_capture_dwords(None, Some(0)), Some(false));
        assert_eq!(classify_game_dvr_capture_dwords(None, None), None);

        // GameDVR advisory fires when Some(true)
        let mut audit = InputLatencyAuditReport::default();
        audit.game_dvr_capture_enabled = Some(true);
        let fast_timer = TimerDiagnostics {
            supported: true,
            current_ms: 0.5,
            min_ms: 0.5,
            max_ms: 15.625,
            global_timer_requests_enabled: Some(true),
            windows_game_mode_enabled: Some(true),
        };
        let mut cfg = crate::config::AppConfig::default();
        cfg.set_gpu_low_latency_mode(crate::config::GpuLowLatencyMode::Ultra);
        let issues = summarize_latency_bottlenecks(&audit, &fast_timer, &cfg);
        assert_eq!(issues.len(), 1);
        assert!(issues[0].contains("GameDVR"));
    }

    #[test]
    fn test_logical_processor_count_handle_pinning_and_prelaunch_handoff_adoption() {
        assert!(logical_processor_count() >= 1);
        assert_eq!(
            logical_processor_count(),
            detect_cpu_topology().total_logical_processors.max(1)
        );

        #[cfg(windows)]
        {
            assert!(!apply_cpu_set_pinning_on_handle(std::ptr::null_mut()));
            assert!(!apply_cpu_set_pinning_on_handle(
                windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE
            ));
        }

        // Under test harness, prelaunch handoff helpers never mutate host OS settings
        let cfg = crate::config::AppConfig::default();
        engage_prelaunch_power_and_game_mode(&cfg);
        assert!(!SessionPowerGuard::engage_power_mode_for_handoff(true));
        assert!(!SessionGameModeGuard::engage_game_mode_for_handoff(true));
        assert!(!SessionPowerGuard::enter(true).is_active());
        assert!(!SessionGameModeGuard::enter(true).is_active());

        // Verify deterministic prelaunch handoff -> watcher adoption -> idle restoration lifecycle
        let original_balanced = WinGuid {
            data1: 0x381B4222,
            data2: 0xF694,
            data3: 0x41F0,
            data4: [0x96, 0x85, 0xFF, 0x5B, 0xB2, 0x60, 0xDF, 0x2E],
        };
        let mut st = crate::config::AppState::default();

        // 1. Pre-launch handoff records original Balanced overlay + GameMode=0
        assert_eq!(
            record_prelaunch_handoff_state(&mut st, Some(&original_balanced), Some(Some(0))),
            (true, true)
        );
        assert!(st.power_mode_managed_by_oxidestrap);
        assert_eq!(
            st.saved_power_overlay_guid.as_deref(),
            Some("381B4222-F694-41F0-9685-FF5BB260DF2E")
        );
        assert!(st.game_mode_managed_by_oxidestrap);
        assert_eq!(st.previous_game_mode_enabled, Some(0));

        // 2. Subsequent --watch enter adopts existing state without clobbering original values
        assert_eq!(
            record_prelaunch_handoff_state(
                &mut st,
                Some(&GUID_OVERLAY_BEST_PERFORMANCE),
                Some(Some(1))
            ),
            (true, true)
        );
        assert_eq!(
            st.saved_power_overlay_guid.as_deref(),
            Some("381B4222-F694-41F0-9685-FF5BB260DF2E")
        );
        assert!(st.game_mode_managed_by_oxidestrap);
        assert_eq!(st.previous_game_mode_enabled, Some(0));

        // 3. While Roblox is still alive, recovery retains both saved entries
        assert!(clear_power_recovery_state_if_idle(&mut st, true).is_none());
        assert!(clear_game_mode_recovery_state_if_idle(&mut st, true).is_none());

        // 4. Once idle, both exact original values are popped for restoration
        let (restored_ov, restored_sc) = clear_power_recovery_state_if_idle(&mut st, false).unwrap();
        assert_eq!(restored_ov, Some(original_balanced));
        assert_eq!(restored_sc, None);
        assert!(!st.power_mode_managed_by_oxidestrap);
        assert_eq!(
            clear_game_mode_recovery_state_if_idle(&mut st, false),
            Some(Some(0))
        );
        assert!(!st.game_mode_managed_by_oxidestrap);
        assert!(st.previous_game_mode_enabled.is_none());
    }

    #[test]
    fn test_power_scheme_policy_and_ac_overlay_dc_deferral() {
        assert_eq!(
            classify_active_power_scheme(&GUID_BALANCED_POWER_SCHEME),
            PowerModeAction::UseBalancedOverlay
        );
        assert_eq!(
            classify_active_power_scheme(&GUID_POWER_SAVER_SCHEME),
            PowerModeAction::SwitchPowerSaverToHighPerf
        );
        assert_eq!(
            classify_active_power_scheme(&GUID_MIN_POWER_SAVINGS),
            PowerModeAction::LeaveUntouched
        );
        // Custom power scheme (e.g., Atlas Power Scheme) must NEVER be modified
        let custom_atlas = WinGuid {
            data1: 0x1111_2222,
            data2: 0x3333,
            data3: 0x4444,
            data4: [0x55, 0x66, 0x77, 0x88, 0x99, 0xAA, 0xBB, 0xCC],
        };
        assert_eq!(
            classify_active_power_scheme(&custom_atlas),
            PowerModeAction::LeaveUntouched
        );

        assert!(should_defer_ac_overlay_restore(true, Some(false)));
        assert!(!should_defer_ac_overlay_restore(true, Some(true)));
        assert!(!should_defer_ac_overlay_restore(true, None));
        assert!(!should_defer_ac_overlay_restore(false, Some(false)));
    }

    #[cfg(windows)]
    #[test]
    fn test_parse_windows_l3_cache_buffer_56_byte_x3d_records_and_truncation_guard() {
        use windows_sys::Win32::System::SystemInformation::{
            RelationCache, CACHE_RELATIONSHIP, GROUP_AFFINITY,
        };

        let record_size = 8 + std::mem::size_of::<CACHE_RELATIONSHIP>();
        assert!(
            record_size <= 56,
            "Single-group CACHE_RELATIONSHIP record is 56B on 64-bit / 52B on 32-bit (smaller than 80B union)"
        );

        let build_record = |cache_bytes: u32, group: u16, mask: usize| -> Vec<u8> {
            let mut rec = vec![0u8; record_size];
            rec[0..4].copy_from_slice(&RelationCache.to_ne_bytes());
            rec[4..8].copy_from_slice(&(record_size as u32).to_ne_bytes());
            let mut cr: CACHE_RELATIONSHIP = unsafe { std::mem::zeroed() };
            cr.Level = 3;
            cr.CacheSize = cache_bytes;
            cr.GroupCount = 0; // Single-group legacy/standard Windows encoding
            cr.Anonymous.GroupMask = GROUP_AFFINITY {
                Mask: mask,
                Group: group,
                Reserved: [0; 3],
            };
            unsafe {
                std::ptr::copy_nonoverlapping(
                    &cr as *const CACHE_RELATIONSHIP as *const u8,
                    rec.as_mut_ptr().add(8),
                    std::mem::size_of::<CACHE_RELATIONSHIP>(),
                );
            }
            rec
        };

        // Two asymmetric X3D CCDs: logical 0..4 -> 96 MiB L3, logical 4..8 -> 32 MiB L3
        let mut entries = Vec::new();
        for i in 0..8u8 {
            entries.push(CpuSetEntry {
                id: 256 + i as u32,
                group: 0,
                logical_index: i,
                core_index: i / 2,
                last_level_cache_index: if i < 4 { 0 } else { 4 },
                efficiency_class: 0,
            });
        }

        let mut buf = Vec::new();
        buf.extend_from_slice(&build_record(96 * 1024 * 1024, 0, 0x0F));
        buf.extend_from_slice(&build_record(32 * 1024 * 1024, 0, 0xF0));

        let parsed = parse_windows_l3_cache_buffer(&buf, &entries);
        let strat = classify_cpu_sets(&entries, &parsed);
        match strat {
            CpuPinStrategy::PinToVcacheCcd {
                vcache_ids,
                vcache_l3_mb,
                other_l3_mb,
            } => {
                assert_eq!(vcache_l3_mb, 96);
                assert_eq!(other_l3_mb, 32);
                assert_eq!(vcache_ids, vec![256, 257, 258, 259]);
            }
            other => panic!("Expected PinToVcacheCcd from 56B records, got {:?}", other),
        }

        // Truncated record shorter than `8 + size_of::<CACHE_RELATIONSHIP>()` must be safely skipped
        let truncated = &buf[..(record_size - 1)];
        assert!(parse_windows_l3_cache_buffer(truncated, &entries).is_empty());
    }
}
