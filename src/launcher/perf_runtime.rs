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
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::OnceLock;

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

/// Classic Windows "High Performance" power scheme (`8C5E7FDA-E8BF-4A96-9A85-A6E23A8C635C`).
pub const GUID_MIN_POWER_SAVINGS: WinGuid = WinGuid {
    data1: 0x8C5E7FDA,
    data2: 0xE8BF,
    data3: 0x4A96,
    data4: [0x9A, 0x85, 0xA6, 0xE2, 0x3A, 0x8C, 0x63, 0x5C],
};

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

    let mut out = Vec::new();
    unsafe {
        let k32 = GetModuleHandleA(b"kernel32.dll\0".as_ptr());
        if k32.is_null() {
            return out;
        }
        let Some(proc_addr) = GetProcAddress(k32, b"GetLogicalProcessorInformationEx\0".as_ptr())
        else {
            return out;
        };
        let get_lpi: GetLogicalProcessorInformationExFn = std::mem::transmute(proc_addr);

        let mut needed: u32 = 0;
        let _ = get_lpi(RelationCache, std::ptr::null_mut(), &mut needed);
        if needed == 0 || needed > 4 * 1024 * 1024 {
            return out;
        }

        let mut buf = vec![0u8; needed as usize];
        if get_lpi(
            RelationCache,
            buf.as_mut_ptr() as *mut SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
            &mut needed,
        ) == 0
        {
            return out;
        }

        let mut offset = 0usize;
        let limit = (needed as usize).min(buf.len());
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
            if size == 0 || offset + size > limit {
                break;
            }
            if rel == RelationCache
                && size >= std::mem::size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>()
            {
                let info = std::ptr::read_unaligned(
                    buf.as_ptr().add(offset) as *const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX
                );
                let cache = info.Anonymous.Cache;
                if cache.Level == 3 && cache.CacheSize > 0 {
                    let ga = cache.Anonymous.GroupMask;
                    let mask = ga.Mask as u64;
                    let group = ga.Group;
                    for e in entries {
                        if e.group == group && e.logical_index < 64 {
                            if (mask & (1u64 << e.logical_index)) != 0 {
                                out.push(((e.group, e.last_level_cache_index), cache.CacheSize));
                            }
                        }
                    }
                }
            }
            offset += size;
        }
    }
    out
}

/// Applies Windows 10/11 soft CPU Set pinning (P-cores on hybrid CPUs or V-Cache CCD on asymmetric X3D)
/// to a target PID using `OpenProcess(PROCESS_SET_LIMITED_INFORMATION)` + `SetProcessDefaultCpuSets`.
/// Safely no-ops on homogeneous CPUs, disabled configs, or test harnesses.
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
    let Some(ids) = topo.strategy.target_cpu_set_ids() else {
        return false;
    };

    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_SET_LIMITED_INFORMATION,
        };

        type SetProcessDefaultCpuSetsFn = unsafe extern "system" fn(
            process: HANDLE,
            cpu_set_ids: *const u32,
            cpu_set_id_count: u32,
        ) -> i32;

        let k32 = GetModuleHandleA(b"kernel32.dll\0".as_ptr());
        if k32.is_null() {
            return false;
        }
        let Some(proc_addr) = GetProcAddress(k32, b"SetProcessDefaultCpuSets\0".as_ptr()) else {
            return false;
        };
        let set_cpu_sets: SetProcessDefaultCpuSetsFn = std::mem::transmute(proc_addr);

        let handle = OpenProcess(PROCESS_SET_LIMITED_INFORMATION, 0, pid);
        if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
            let ok = set_cpu_sets(handle, ids.as_ptr(), ids.len() as u32) != 0;
            CloseHandle(handle);
            return ok;
        }
    }

    let _ = ids;
    false
}

/// Protects a process handle from background Windows Memory Manager working-set trimming
/// (`ProcessMemoryPriority = 0`, `MEMORY_PRIORITY_NORMAL = 5`).
#[cfg(windows)]
pub(crate) unsafe fn apply_memory_priority_normal_on_handle(
    handle: windows_sys::Win32::Foundation::HANDLE,
) -> bool {
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

    #[repr(C)]
    struct MemoryPriorityInfo {
        memory_priority: u32,
    }

    type SetProcessInformationFn = unsafe extern "system" fn(
        h_process: HANDLE,
        process_information_class: i32,
        process_information: *const core::ffi::c_void,
        process_information_size: u32,
    ) -> i32;

    let k32 = GetModuleHandleA(b"kernel32.dll\0".as_ptr());
    if !k32.is_null() {
        if let Some(proc_addr) = GetProcAddress(k32, b"SetProcessInformation\0".as_ptr()) {
            let set_proc_info: SetProcessInformationFn = std::mem::transmute(proc_addr);
            // ProcessMemoryPriority = 0, MEMORY_PRIORITY_NORMAL = 5
            let mem_info = MemoryPriorityInfo { memory_priority: 5 };
            return set_proc_info(
                handle,
                0,
                &mem_info as *const _ as *const core::ffi::c_void,
                std::mem::size_of::<MemoryPriorityInfo>() as u32,
            ) != 0;
        }
    }
    false
}

/// Opts the CURRENT OxideStrap process (e.g., windowless `--watch` / `--watch --studio`) out of
/// Windows 11 `PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION` so our timer resolution requests
/// are never silently ignored while running in the background.
pub fn opt_out_current_process_timer_throttling() -> bool {
    if crate::launcher::gpu_driver::is_test_harness_active() {
        return false;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::HANDLE;
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;

        #[repr(C)]
        struct ProcessPowerThrottlingState {
            version: u32,
            control_mask: u32,
            state_mask: u32,
        }

        type SetProcessInformationFn = unsafe extern "system" fn(
            h_process: HANDLE,
            process_information_class: i32,
            process_information: *const core::ffi::c_void,
            process_information_size: u32,
        ) -> i32;

        let k32 = GetModuleHandleA(b"kernel32.dll\0".as_ptr());
        if !k32.is_null() {
            if let Some(proc_addr) = GetProcAddress(k32, b"SetProcessInformation\0".as_ptr()) {
                let set_proc_info: SetProcessInformationFn = std::mem::transmute(proc_addr);
                let high_qos = ProcessPowerThrottlingState {
                    version: 1,
                    control_mask: 0x1 | 0x4,
                    state_mask: 0,
                };
                return set_proc_info(
                    GetCurrentProcess(),
                    4,
                    &high_qos as *const _ as *const core::ffi::c_void,
                    std::mem::size_of::<ProcessPowerThrottlingState>() as u32,
                ) != 0;
            }
        }
    }
    false
}

static SUB_MS_TIMER_REFS: AtomicUsize = AtomicUsize::new(0);
static ACTIVE_SUB_MS_TARGET_100NS: AtomicU32 = AtomicU32::new(0);

/// Requests hardware-clamped `0.500ms` (`5000` 100-ns units) kernel timer precision via `ntdll!NtSetTimerResolution`
/// after opting the current process out of Windows 11 `IGNORE_TIMER_RESOLUTION`.
pub fn enable_sub_ms_timer() -> Option<u32> {
    if crate::launcher::gpu_driver::is_test_harness_active() {
        return None;
    }
    let _ = opt_out_current_process_timer_throttling();

    let prev = SUB_MS_TIMER_REFS.fetch_add(1, Ordering::SeqCst);
    if prev > 0 {
        let cur = ACTIVE_SUB_MS_TARGET_100NS.load(Ordering::SeqCst);
        return if cur > 0 { Some(cur) } else { None };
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
                ACTIVE_SUB_MS_TARGET_100NS.store(desired, Ordering::SeqCst);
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
    let released = SUB_MS_TIMER_REFS
        .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |v| {
            Some(v.saturating_sub(1))
        })
        .map(|prev| prev == 1)
        .unwrap_or(false);

    if released {
        let target = ACTIVE_SUB_MS_TARGET_100NS.swap(0, Ordering::SeqCst);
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
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::FreeLibrary;
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleHandleA, GetProcAddress, LoadLibraryW,
    };

    type PowerGetEffectiveOverlaySchemeFn = unsafe extern "system" fn(*mut WinGuid) -> u32;
    type PowerSetActiveOverlaySchemeFn = unsafe extern "system" fn(*const WinGuid) -> u32;
    type PowerGetActiveSchemeFn =
        unsafe extern "system" fn(*mut core::ffi::c_void, *mut *mut WinGuid) -> u32;
    type PowerSetActiveSchemeFn =
        unsafe extern "system" fn(*mut core::ffi::c_void, *const WinGuid) -> u32;
    type LocalFreeFn = unsafe extern "system" fn(*mut core::ffi::c_void) -> *mut core::ffi::c_void;

    fn load_powrprof() -> windows_sys::Win32::Foundation::HMODULE {
        let wide: Vec<u16> = OsStr::new("powrprof.dll")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe { LoadLibraryW(wide.as_ptr()) }
    }

    pub fn try_get_and_set_overlay(target: &WinGuid) -> Option<WinGuid> {
        unsafe {
            let hmod = load_powrprof();
            if hmod.is_null() {
                return None;
            }
            let res = (|| {
                let get_p = GetProcAddress(hmod, b"PowerGetEffectiveOverlayScheme\0".as_ptr())
                    .or_else(|| GetProcAddress(hmod, b"PowerGetActualOverlayScheme\0".as_ptr()))?;
                let set_p = GetProcAddress(hmod, b"PowerSetActiveOverlayScheme\0".as_ptr())?;
                let get_fn: PowerGetEffectiveOverlaySchemeFn = std::mem::transmute(get_p);
                let set_fn: PowerSetActiveOverlaySchemeFn = std::mem::transmute(set_p);

                let mut prev = WinGuid {
                    data1: 0,
                    data2: 0,
                    data3: 0,
                    data4: [0; 8],
                };
                if get_fn(&mut prev) != 0 {
                    return None;
                }
                if prev == *target {
                    return None;
                }
                if set_fn(target as *const WinGuid) == 0 {
                    Some(prev)
                } else {
                    None
                }
            })();
            FreeLibrary(hmod);
            res
        }
    }

    pub fn restore_overlay(prev: &WinGuid) -> bool {
        unsafe {
            let hmod = load_powrprof();
            if hmod.is_null() {
                return false;
            }
            let ok = if let Some(set_p) =
                GetProcAddress(hmod, b"PowerSetActiveOverlayScheme\0".as_ptr())
            {
                let set_fn: PowerSetActiveOverlaySchemeFn = std::mem::transmute(set_p);
                set_fn(prev as *const WinGuid) == 0
            } else {
                false
            };
            FreeLibrary(hmod);
            ok
        }
    }

    pub fn try_get_and_set_classic_scheme(target: &WinGuid) -> Option<WinGuid> {
        unsafe {
            let hmod = load_powrprof();
            if hmod.is_null() {
                return None;
            }
            let res = (|| {
                let get_p = GetProcAddress(hmod, b"PowerGetActiveScheme\0".as_ptr())?;
                let set_p = GetProcAddress(hmod, b"PowerSetActiveScheme\0".as_ptr())?;
                let get_fn: PowerGetActiveSchemeFn = std::mem::transmute(get_p);
                let set_fn: PowerSetActiveSchemeFn = std::mem::transmute(set_p);

                let mut raw_ptr: *mut WinGuid = std::ptr::null_mut();
                if get_fn(std::ptr::null_mut(), &mut raw_ptr) != 0 || raw_ptr.is_null() {
                    return None;
                }
                let prev = *raw_ptr;
                let k32 = GetModuleHandleA(b"kernel32.dll\0".as_ptr());
                if !k32.is_null() {
                    if let Some(lf) = GetProcAddress(k32, b"LocalFree\0".as_ptr()) {
                        let local_free: LocalFreeFn = std::mem::transmute(lf);
                        let _ = local_free(raw_ptr as *mut core::ffi::c_void);
                    }
                }
                if prev == *target {
                    return None;
                }
                if set_fn(std::ptr::null_mut(), target as *const WinGuid) == 0 {
                    Some(prev)
                } else {
                    None
                }
            })();
            FreeLibrary(hmod);
            res
        }
    }

    pub fn restore_classic_scheme(prev: &WinGuid) -> bool {
        unsafe {
            let hmod = load_powrprof();
            if hmod.is_null() {
                return false;
            }
            let ok = if let Some(set_p) = GetProcAddress(hmod, b"PowerSetActiveScheme\0".as_ptr()) {
                let set_fn: PowerSetActiveSchemeFn = std::mem::transmute(set_p);
                set_fn(std::ptr::null_mut(), prev as *const WinGuid) == 0
            } else {
                false
            };
            FreeLibrary(hmod);
            ok
        }
    }
}

/// Crash-safe RAII guard that temporarily enables Windows "Best Performance" power mode
/// (strictly on AC power) while any Roblox Player or Roblox Studio instance is running,
/// persisting the original GUID in `AppState` and restoring it once the last instance closes.
pub struct SessionPowerGuard {
    active: bool,
}

impl SessionPowerGuard {
    pub fn enter(enabled: bool) -> Self {
        if crate::launcher::gpu_driver::is_test_harness_active()
            || crate::launcher::process::is_test_safety_guard_active()
            || !should_engage_best_performance_power(enabled, is_on_ac_power())
        {
            return Self { active: false };
        }

        #[cfg(windows)]
        {
            let mut state = crate::config::AppState::load_raw();
            if state.power_mode_managed_by_oxidestrap {
                // Another active OxideStrap watcher already saved the original GUID & engaged Best Performance.
                return Self { active: true };
            }

            if let Some(prev_overlay) =
                power_api::try_get_and_set_overlay(&GUID_OVERLAY_BEST_PERFORMANCE)
            {
                state.saved_power_overlay_guid = Some(format_win_guid(&prev_overlay));
                state.saved_power_scheme_guid = None;
                state.power_mode_managed_by_oxidestrap = true;
                let _ = state.save();
                return Self { active: true };
            }

            if let Some(prev_scheme) =
                power_api::try_get_and_set_classic_scheme(&GUID_MIN_POWER_SAVINGS)
            {
                state.saved_power_overlay_guid = None;
                state.saved_power_scheme_guid = Some(format_win_guid(&prev_scheme));
                state.power_mode_managed_by_oxidestrap = true;
                let _ = state.save();
                return Self { active: true };
            }
        }

        Self { active: false }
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
    if !crate::launcher::process::find_roblox_pids().is_empty()
        || !crate::launcher::process::find_roblox_studio_pids().is_empty()
    {
        return;
    }

    let mut state = crate::config::AppState::load_raw();
    if !state.power_mode_managed_by_oxidestrap {
        return;
    }

    #[cfg(windows)]
    {
        if let Some(ref ov_str) = state.saved_power_overlay_guid {
            if let Some(guid) = parse_win_guid(ov_str) {
                let _ = power_api::restore_overlay(&guid);
            }
        }
        if let Some(ref sc_str) = state.saved_power_scheme_guid {
            if let Some(guid) = parse_win_guid(sc_str) {
                let _ = power_api::restore_classic_scheme(&guid);
            }
        }
    }

    state.saved_power_overlay_guid = None;
    state.saved_power_scheme_guid = None;
    state.power_mode_managed_by_oxidestrap = false;
    let _ = state.save();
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
}
